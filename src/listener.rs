use std::{io, net::Ipv4Addr};

use tokio::net::{TcpListener, TcpSocket};

/// How much the system may keep of a connection in each direction. This counts as memory of the container and grows to several
/// megabytes otherwise, for each of the many clients that send or fetch a large file. The proxy is so near that more is not faster.
const BUFFER_BYTES: u32 = 96 * 1024;
/// How many connections may wait to be accepted. This is what a listener has that nothing is said about.
const BACKLOG: u32 = 1024;

/// Listens for the requests of the proxy. Connections take over the settings of the listener.
pub fn listen(port: u16) -> io::Result<TcpListener> {
    let socket = TcpSocket::new_v4()?;
    // As a listener of tokio, so that a server can start right after another one has ended.
    socket.set_reuseaddr(true)?;
    socket.set_recv_buffer_size(BUFFER_BYTES)?;
    socket.set_send_buffer_size(BUFFER_BYTES)?;
    socket.bind((Ipv4Addr::UNSPECIFIED, port).into())?;
    socket.listen(BACKLOG)
}

#[cfg(test)]
mod tests {
    use std::{net::TcpStream, os::fd::OwnedFd};

    use super::*;

    #[tokio::test]
    async fn keeps_little_of_each_connection() {
        // Only a socket that does not listen yet tells its sizes, so the listener has to pass for one.
        let listener = OwnedFd::from(listen(0).unwrap().into_std().unwrap());
        let socket = TcpSocket::from_std_stream(TcpStream::from(listener));
        // Linux counts what it needs to manage the content as well, which doubles the size.
        let expected = if cfg!(target_os = "linux") {
            2 * BUFFER_BYTES
        } else {
            BUFFER_BYTES
        };
        assert_eq!(socket.recv_buffer_size().unwrap(), expected);
        assert_eq!(socket.send_buffer_size().unwrap(), expected);
    }
}
