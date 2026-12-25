use std::{
    collections::HashMap,
    fmt::{Debug, Write},
    sync::{Arc, LazyLock},
    time::Duration,
};

use async_imap::{
    Client, Session,
    error::Error as ImapError,
    imap_proto::{MessageSection, Response, ResponseCode, SectionPath, Status, rfc4315::UidSetMember},
    types::{Fetch, Flag as ServerFlag, NameAttribute},
};
use futures_util::{Stream, TryStreamExt};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpStream,
    time::{Instant, timeout, timeout_at},
};
use tokio_rustls::{
    TlsConnector,
    rustls::{ClientConfig, RootCertStore, crypto::aws_lc_rs, pki_types::ServerName},
};

use super::{
    folder::stored_id,
    folder_name,
    imap_stream::{ImapStream, MAX_NAME_BYTES},
    mailbox::{FolderPosition, MailboxError, Result},
    remote::{Batch, Changes, Flag, FolderCounts, FolderKind, MessageState, RemoteFile, RemoteFolder, RemoteMessage, decode_part},
    server::{Endpoint, MailServer, TEST_TIMEOUT},
    upload,
};
use crate::public_host;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const RESPONSE_TIMEOUT: Duration = Duration::from_mins(1);
const PAGE_SIZE: usize = 100;
/// Servers limit the length of a command.
const MAX_IDS_PER_COMMAND: usize = 500;
/// The largest message that is fetched, with the files in it. Hardly any provider delivers larger ones.
const MAX_FETCHED_BYTES: usize = 100 * 1024 * 1024;
const MARK_AS_DELETED: &str = "+FLAGS.SILENT (\\Deleted)";
const KEEP: &str = "-FLAGS.SILENT (\\Deleted)";

static TLS: LazyLock<TlsConnector> = LazyLock::new(|| {
    let roots = RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    let config = ClientConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .expect("the provider supports the default versions")
        .with_root_certificates(roots)
        .with_no_client_auth();
    TlsConnector::from(Arc::new(config))
});

trait Connection: AsyncRead + AsyncWrite + Debug + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Debug + Send + Unpin> Connection for T {}

/// A session with an IMAP server.
pub struct Imap(Session<ImapStream<Box<dyn Connection>>>);

async fn within<T, E: Into<MailboxError>>(limit: Duration, work: impl Future<Output = Result<T, E>>) -> Result<T> {
    timeout(limit, work).await.map_err(|_| MailboxError::Timeout)?.map_err(Into::into)
}

async fn answer<T>(work: impl Future<Output = Result<T, ImapError>>) -> Result<T> {
    within(RESPONSE_TIMEOUT, work).await
}

/// Waits for every item of an answer, however long all of them take together.
async fn collect<T>(items: impl Stream<Item = Result<T, ImapError>>) -> Result<Vec<T>> {
    let mut items = std::pin::pin!(items);
    let mut collected = Vec::new();
    while let Some(item) = answer(async { items.try_next().await }).await? {
        collected.push(item);
    }
    Ok(collected)
}

async fn encrypt(endpoint: &Endpoint, stream: TcpStream) -> Result<Box<dyn Connection>> {
    let name = ServerName::try_from(endpoint.host.clone()).map_err(|_| MailboxError::InvalidHost)?;
    Ok(Box::new(within(CONNECT_TIMEOUT, TLS.connect(name, stream)).await?))
}

async fn open(endpoint: &Endpoint) -> Result<Client<ImapStream<Box<dyn Connection>>>> {
    let connect = || {
        within(CONNECT_TIMEOUT, async {
            let addresses = public_host::look_up(&endpoint.host, endpoint.port).await?;
            TcpStream::connect(&*addresses).await
        })
    };
    if endpoint.is_encrypted {
        return greeted(encrypt(endpoint, connect().await?).await?).await;
    }
    // Encrypts the connection after all if the server can.
    let mut client = greeted(connect().await?).await?;
    let can_encrypt = match answer(client.run_command_and_check_ok("STARTTLS", None)).await {
        Ok(()) => true,
        Err(MailboxError::Refused(_)) => false,
        Err(error) => return Err(error),
    };
    let stream = client.into_inner().into_inner();
    let stream = if can_encrypt {
        encrypt(endpoint, stream).await?
    } else {
        Box::new(stream)
    };
    Ok(Client::new(ImapStream::new(stream)))
}

async fn greeted<T: Connection>(stream: T) -> Result<Client<ImapStream<T>>> {
    let mut client = Client::new(ImapStream::new(stream));
    within(RESPONSE_TIMEOUT, client.read_response())
        .await?
        .ok_or(ImapError::ConnectionLost)?;
    Ok(client)
}

/// The numbers in a set such as `3,7:9`, in the order in which they are written.
fn numbers(set: &[UidSetMember]) -> impl Iterator<Item = u32> {
    set.iter().flat_map(|member| match member {
        UidSetMember::UidRange(range) => range.clone(),
        UidSetMember::Uid(uid) => *uid..=*uid,
    })
}

/// Pairs the numbers of messages with those of their copies. Servers may name many more than were asked for.
fn numbers_of_copies(uids: &[u32], from: &[UidSetMember], to: &[UidSetMember]) -> impl Iterator<Item = (u32, u32)> {
    numbers(from)
        .zip(numbers(to))
        .take(uids.len())
        .filter(|(uid, _)| uids.contains(uid))
}

fn special_kind(attributes: &[NameAttribute<'_>]) -> Option<FolderKind> {
    attributes.iter().find_map(|attribute| match attribute {
        NameAttribute::Sent => Some(FolderKind::Sent),
        NameAttribute::Drafts => Some(FolderKind::Drafts),
        NameAttribute::Trash => Some(FolderKind::Trash),
        NameAttribute::Junk => Some(FolderKind::Spam),
        NameAttribute::Archive => Some(FolderKind::Archive),
        NameAttribute::All | NameAttribute::Flagged => Some(FolderKind::Custom),
        _ => None,
    })
}

fn cannot_be_opened(attribute: &NameAttribute<'_>) -> bool {
    match attribute {
        NameAttribute::NoSelect => true,
        NameAttribute::Extension(name) => name.eq_ignore_ascii_case("\\NonExistent"),
        _ => false,
    }
}

fn list(uids: &[u32]) -> String {
    let mut list = String::new();
    for uid in uids {
        let separator = if list.is_empty() { "" } else { "," };
        write!(list, "{separator}{uid}").expect("writing to a string cannot fail");
    }
    list
}

fn uids(message_ids: &[&str]) -> Vec<u32> {
    message_ids.iter().filter_map(|id| id.parse().ok()).collect()
}

fn read(fetched: &Fetch) -> Option<RemoteMessage> {
    let state = MessageState {
        uid: fetched.uid?,
        is_read: fetched.flags().any(|flag| flag == ServerFlag::Seen),
        is_starred: fetched.flags().any(|flag| flag == ServerFlag::Flagged),
        is_draft: fetched.flags().any(|flag| flag == ServerFlag::Draft),
        received_at: fetched.internal_date().map(|date| date.to_utc().into()),
    };
    Some(RemoteMessage::parse(fetched.body()?, state))
}

impl Imap {
    pub async fn connect(server: &MailServer) -> Result<Self> {
        let client = open(&server.imap).await?;
        let login = async {
            let session = client.login(&server.username, &server.password).await;
            session.map_err(|(error, _)| error)
        };
        Ok(Self(answer(login).await?))
    }

    /// Signs in and leaves again.
    pub async fn test(server: &MailServer) -> Result<()> {
        let end = Instant::now() + TEST_TIMEOUT;
        let session = timeout_at(end, Self::connect(server)).await.map_err(|_| MailboxError::Timeout)??;
        // The server has let the user in, so it does not matter whether it says goodbye.
        timeout_at(end, session.close()).await.ok();
        Ok(())
    }

    pub async fn close(mut self) {
        if let Err(error) = answer(self.0.logout()).await {
            tracing::debug!(%error, "a mail server did not say goodbye");
        }
    }

    pub async fn folders(&mut self) -> Result<Vec<RemoteFolder>> {
        let names = collect(answer(self.0.list(Some(""), Some("*"))).await?).await?;
        let mut folders: Vec<_> = names
            .iter()
            .filter(|name| !name.attributes().iter().any(cannot_be_opened))
            .map(|folder| {
                let id = folder_name::decode(folder.name());
                let name = match folder.delimiter() {
                    Some(delimiter) => id.rsplit(delimiter).next().unwrap_or(&id),
                    None => &id,
                }
                .to_owned();
                let kind = special_kind(folder.attributes()).unwrap_or_else(|| folder_name::kind(&id, &name));
                RemoteFolder { id, name, kind }
            })
            .collect();
        folders.sort_by(|a, b| (a.kind, &a.name).cmp(&(b.kind, &b.name)));
        Ok(folders)
    }

    /// Whether a folder is gone. Every mailbox has some folders, so a server that lists none has just not answered.
    async fn has_lost(&mut self, folder_id: &str) -> Result<bool> {
        let folders = self.folders().await?;
        Ok(!folders.is_empty() && folders.iter().all(|folder| stored_id(&folder.id) != folder_id))
    }

    /// Counts the messages in folders. Those that the server does not count are reported as empty.
    pub async fn counts(&mut self, folder_ids: &[&str]) -> Vec<FolderCounts> {
        let mut counts = Vec::with_capacity(folder_ids.len());
        for id in folder_ids {
            let status = answer(self.0.status(folder_name::encode(id), "(MESSAGES UNSEEN)")).await;
            counts.push(status.map_or_else(
                |_| FolderCounts::default(),
                |status| FolderCounts {
                    messages: status.exists.try_into().unwrap_or(i32::MAX),
                    unread: status.unseen.unwrap_or_default().try_into().unwrap_or(i32::MAX),
                },
            ));
        }
        counts
    }

    pub async fn changes(&mut self, folder: &FolderPosition<'_>) -> Result<Changes> {
        let last_uid = folder.cursor.and_then(|cursor| cursor.parse::<u32>().ok()).filter(|uid| *uid > 0);
        let first = last_uid.map_or(1, |uid| uid.saturating_add(1));
        let (_, mut uids) = self.uids(folder.id, first, None).await?;
        if last_uid.is_none() {
            // Only the latest messages are fetched at first. Older ones follow when they are asked for.
            uids.drain(..uids.len().saturating_sub(PAGE_SIZE));
        }
        uids.truncate(PAGE_SIZE);
        Ok(Changes {
            cursor: uids.last().map(u32::to_string).or_else(|| folder.cursor.map(str::to_owned)),
            messages: self.messages(&uids).await?,
            ..Changes::default()
        })
    }

    pub async fn older_messages(&mut self, folder: &FolderPosition<'_>, limit: usize) -> Result<Batch> {
        let before = folder.cursor.and_then(|cursor| cursor.parse::<u32>().ok()).filter(|uid| *uid > 0);
        let (total, uids) = match before {
            Some(1) => {
                return Ok(Batch {
                    messages: Vec::new(),
                    cursor: None,
                    total_estimate: None,
                });
            }
            before => self.uids(folder.id, 1, before.map(|uid: u32| uid - 1)).await?,
        };
        let (rest, batch) = uids.split_at(uids.len().saturating_sub(limit));
        Ok(Batch {
            messages: self.messages(batch).await?,
            cursor: batch.first().filter(|_| !rest.is_empty()).map(u32::to_string),
            total_estimate: total.try_into().ok(),
        })
    }

    /// Opens a folder for reading, counts its messages and lists those in a range from the oldest to the latest.
    async fn uids(&mut self, folder_id: &str, first: u32, last: Option<u32>) -> Result<(u32, Vec<u32>)> {
        let folder = answer(self.0.examine(folder_name::encode(folder_id))).await?;
        if folder.exists == 0 {
            return Ok((0, Vec::new()));
        }
        let end = last.map_or_else(|| "*".to_owned(), |last| last.to_string());
        let found = answer(self.0.uid_search(format!("UID {first}:{end}"))).await?;
        // The latest message is part of every range without an end.
        let mut uids: Vec<_> = found.into_iter().filter(|uid| *uid >= first).collect();
        uids.sort_unstable();
        Ok((folder.exists, uids))
    }

    async fn messages(&mut self, uids: &[u32]) -> Result<Vec<RemoteMessage>> {
        if uids.is_empty() {
            return Ok(Vec::new());
        }
        self.fetch(&list(uids), "(UID FLAGS INTERNALDATE BODY.PEEK[])", read).await
    }

    /// Reads parts of messages, for which the server may send more than usual.
    async fn fetch<T>(&mut self, uids: &str, query: &str, read: impl Fn(&Fetch) -> Option<T>) -> Result<Vec<T>> {
        self.0.get_mut().allow_literals_of(MAX_FETCHED_BYTES);
        let parts = async {
            let mut fetched = std::pin::pin!(answer(self.0.uid_fetch(uids, query)).await?);
            let mut parts = Vec::new();
            while let Some(message) = answer(async { fetched.try_next().await }).await? {
                parts.extend(read(&message));
            }
            Ok(parts)
        };
        let parts = parts.await;
        self.0.get_mut().allow_literals_of(MAX_NAME_BYTES);
        parts
    }

    pub async fn set_flag(&mut self, folder_id: &str, message_ids: &[&str], flag: Flag, is_set: bool) -> Result<()> {
        answer(self.0.select(folder_name::encode(folder_id))).await?;
        let sign = if is_set { '+' } else { '-' };
        let flag = match flag {
            Flag::Read => "\\Seen",
            Flag::Starred => "\\Flagged",
        };
        self.store(&uids(message_ids), &format!("{sign}FLAGS.SILENT ({flag})")).await
    }

    async fn store(&mut self, uids: &[u32], change: &str) -> Result<()> {
        for uids in uids.chunks(MAX_IDS_PER_COMMAND) {
            self.run(&format!("UID STORE {} {change}", list(uids)), &[]).await?;
        }
        Ok(())
    }

    pub async fn move_messages(&mut self, from: &str, to: &str, message_ids: &[&str]) -> Result<HashMap<String, String>> {
        let uids = uids(message_ids);
        let capabilities = answer(self.0.capabilities()).await?;
        answer(self.0.select(folder_name::encode(from))).await?;
        let command = if capabilities.has_str("MOVE") { "MOVE" } else { "COPY" };
        let target = folder_name::encode(to).replace('\\', "\\\\").replace('"', "\\\"");
        let mut moved = HashMap::new();
        for uids in uids.chunks(MAX_IDS_PER_COMMAND) {
            let command = format!("UID {command} {} \"{target}\"", list(uids));
            moved.extend(self.run(&command, uids).await?);
        }
        if command == "COPY" {
            let can_name_messages = capabilities.has_str("UIDPLUS");
            if let Err(error) = self.store(&uids, MARK_AS_DELETED).await {
                if can_name_messages && matches!(error, MailboxError::Refused(_)) {
                    self.remove_copies(to, moved.values().copied().collect()).await;
                }
                return Err(error);
            }
            // The copies are there, so the messages were moved. The originals stay marked, and the server removes them together with
            // others later. If they came back instead, every other attempt would leave another copy.
            if let Err(error) = self.expunge(&uids, can_name_messages).await {
                tracing::warn!(%error, "a mail server still keeps the originals of messages that were moved");
            }
        }
        Ok(moved.into_iter().map(|(old, new)| (old.to_string(), new.to_string())).collect())
    }

    /// Takes copies back whose originals stay where they are.
    async fn remove_copies(&mut self, folder_id: &str, copies: Vec<u32>) {
        let removal = async {
            answer(self.0.select(folder_name::encode(folder_id))).await?;
            self.remove(&copies, true).await
        };
        if let Err(error) = removal.await {
            tracing::warn!(%error, "a mail server keeps copies of messages that could not be moved");
        }
    }

    /// Runs a command that changes messages, and returns under which numbers the given ones arrived if it copies them.
    /// The library would not say when the server refuses it.
    async fn run(&mut self, command: &str, uids: &[u32]) -> Result<HashMap<u32, u32>> {
        let tag = answer(self.0.run_command(command)).await?;
        let mut copied = HashMap::new();
        loop {
            let response = within(RESPONSE_TIMEOUT, self.0.read_response())
                .await?
                .ok_or(ImapError::ConnectionLost)?;
            let (outcome, end) = match response.parsed() {
                Response::Data { outcome, .. } => (outcome, None),
                Response::Done {
                    tag: finished,
                    status,
                    outcome,
                } => (outcome, (*finished == tag).then_some(status)),
                _ => continue,
            };
            if let Some(ResponseCode::CopyUid(_, from, to)) = &outcome.code {
                copied.extend(numbers_of_copies(uids, from, to));
            }
            let reason = || outcome.information.as_deref().unwrap_or_default().to_owned();
            match end {
                None => {}
                Some(Status::Ok) => return Ok(copied),
                Some(Status::No) => return Err(ImapError::No(reason()).into()),
                Some(_) => return Err(ImapError::Bad(reason()).into()),
            }
        }
    }

    pub async fn delete_messages(&mut self, folder_id: &str, message_ids: &[&str]) -> Result<()> {
        let capabilities = answer(self.0.capabilities()).await?;
        if let Err(error) = answer(self.0.select(folder_name::encode(folder_id))).await {
            let is_refused = matches!(error, MailboxError::Refused(_));
            // A folder that is gone took its messages with it.
            return if is_refused && self.has_lost(folder_id).await? {
                Ok(())
            } else {
                Err(error)
            };
        }
        self.remove(&uids(message_ids), capabilities.has_str("UIDPLUS")).await
    }

    /// Removes messages from the open folder for good. When the server keeps them, they do not stay marked, since they would
    /// disappear together with others later.
    async fn remove(&mut self, uids: &[u32], can_name_messages: bool) -> Result<()> {
        self.store(uids, MARK_AS_DELETED).await?;
        let removed = self.expunge(uids, can_name_messages).await;
        if let Err(MailboxError::Refused(_)) = removed
            && let Err(error) = self.store(uids, KEEP).await
        {
            tracing::warn!(%error, "messages that a mail server did not delete are still marked as deleted there");
        }
        removed
    }

    /// Removes marked messages. Not every server can remove only some of them.
    async fn expunge(&mut self, uids: &[u32], can_name_messages: bool) -> Result<()> {
        if !can_name_messages {
            return self.run("EXPUNGE", &[]).await.map(drop);
        }
        for uids in uids.chunks(MAX_IDS_PER_COMMAND) {
            self.run(&format!("UID EXPUNGE {}", list(uids)), &[]).await?;
        }
        Ok(())
    }

    pub async fn attachment(&mut self, folder_id: &str, message_id: &str, number: &str) -> Result<RemoteFile> {
        let path: Vec<u32> = number
            .split('.')
            .map(str::parse)
            .collect::<Result<_, _>>()
            .map_err(|_| MailboxError::NoAttachment)?;
        let uid: u32 = message_id.parse().map_err(|_| MailboxError::NoAttachment)?;
        answer(self.0.examine(folder_name::encode(folder_id))).await?;
        let query = format!("(BODY.PEEK[{number}.MIME] BODY.PEEK[{number}])");
        let read = |fetched: &Fetch| {
            let head = fetched.section(&SectionPath::Part(path.clone(), Some(MessageSection::Mime)))?;
            decode_part(head, fetched.section(&SectionPath::Part(path.clone(), None))?)
        };
        let files = self.fetch(&uid.to_string(), &query, read).await?;
        let file = files.into_iter().next().ok_or(MailboxError::NoAttachment)?;
        if file.content.len() > upload::MAX_FILE_BYTES {
            return Err(MailboxError::TooLarge);
        }
        Ok(file)
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::AsyncWriteExt;

    use super::*;

    #[test]
    fn reads_sets_of_numbers() {
        let set = [UidSetMember::Uid(3), UidSetMember::UidRange(7..=9)];
        assert_eq!(numbers(&set).collect::<Vec<_>>(), [3, 7, 8, 9]);
        assert_eq!(list(&[3, 7, 8]), "3,7,8");
    }

    #[test]
    fn only_pairs_the_numbers_that_were_asked_for() {
        let range = |first, last| UidSetMember::UidRange(first..=last);
        let pairs = |uids: &[u32], from, to| numbers_of_copies(uids, &[from], &[to]).collect::<Vec<_>>();
        assert_eq!(pairs(&[3, 4], range(3, 4), range(8, 9)), [(3, 8), (4, 9)]);
        assert_eq!(pairs(&[2], range(1, u32::MAX), range(1, u32::MAX)), []);
        assert_eq!(pairs(&[1, 5], range(1, u32::MAX), range(7, u32::MAX)), [(1, 7)]);
        assert_eq!(pairs(&[], range(1, u32::MAX), range(1, u32::MAX)), []);
    }

    #[tokio::test]
    async fn never_repeats_what_it_cannot_read() {
        for greeting in ["J\0\0\0\n9.7.4\0caching_sha2_password\0", "HTTP/1.1 400 Bad Request\r\n\r\n"] {
            let (mut server, client) = tokio::io::duplex(256);
            server.write_all(greeting.as_bytes()).await.unwrap();
            let error = greeted(client).await.unwrap_err();
            assert_eq!(error.to_string(), "the answer of the mail server cannot be read", "{greeting:?}");
        }
    }
}
