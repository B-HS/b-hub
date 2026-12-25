use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{error::Result, extract::read_part};

#[derive(Clone, Copy, Debug, Deserialize, sqlx::Type, strum::AsRefStr)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum ResumeType {
    Resume,
    Cv,
    Web,
}

/// What a resume contains, depending on its type.
#[derive(Deserialize, Serialize)]
#[serde(untagged)]
pub enum Content {
    Resume(Box<JapaneseResume>),
    Cv(Box<CareerHistory>),
    Web(Box<WebResume>),
}

impl Content {
    /// Reads the `data` of a request as the content of a resume of this type.
    pub fn read(kind: ResumeType, data: Value) -> Result<Self> {
        Ok(match kind {
            ResumeType::Resume => Self::Resume(read_part("data", data)?),
            ResumeType::Cv => Self::Cv(read_part("data", data)?),
            ResumeType::Web => Self::Web(read_part("data", data)?),
        })
    }

    /// Reads the new content of a stored resume of this type. Content of the other types is accepted as well.
    /// Whatever fits none of them is compared with the type of the resume.
    pub fn read_changed(kind: ResumeType, data: Value) -> Result<Self> {
        Self::read(kind, data.clone()).or_else(|error| serde_json::from_value(data).map_err(|_| error))
    }
}

#[derive(Deserialize, Serialize)]
enum Gender {
    #[serde(rename = "男")]
    Male,
    #[serde(rename = "女")]
    Female,
    #[serde(rename = "")]
    Unspecified,
}

#[derive(Deserialize, Serialize)]
enum Presence {
    #[serde(rename = "有")]
    Yes,
    #[serde(rename = "無")]
    No,
    #[serde(rename = "")]
    Unspecified,
}

#[derive(Deserialize, Serialize)]
struct Contact {
    furigana: String,
    postal: String,
    address: String,
    phone: String,
    email: String,
}

#[derive(Deserialize, Serialize)]
struct HistoryLine {
    year: String,
    month: String,
    content: String,
}

#[derive(Deserialize, Serialize, Validate)]
#[garde(allow_unvalidated)]
pub struct JapaneseResume {
    name_furigana: String,
    name: String,
    gender: Gender,
    birthday_year: String,
    birthday_month: String,
    birthday_day: String,
    age: String,
    photo: String,
    contact: Contact,
    emergency: Contact,
    history: Vec<HistoryLine>,
    qualifications: Vec<HistoryLine>,
    self_promotion: String,
    commuting_hours: String,
    commuting_minutes: String,
    dependents: String,
    marital_status: Presence,
    spouse_obligation: Presence,
    objective: String,
    creation_year: String,
    creation_month: String,
    creation_day: String,
}

#[derive(Deserialize, Serialize)]
struct Experience {
    environments: String,
    languages: String,
    frameworks: String,
    infrastructure: String,
    tools: String,
}

#[derive(Deserialize, Serialize)]
struct Overview {
    title: String,
    period: String,
    content: String,
    tech_stack: String,
}

#[derive(Deserialize, Serialize)]
struct Job {
    title: String,
    period_from: String,
    period_to: String,
    period_span: String,
    kind: String,
    role: String,
    size: String,
    content: String,
    lang: String,
    tools: String,
}

#[derive(Deserialize, Serialize, Validate)]
#[garde(allow_unvalidated)]
pub struct CareerHistory {
    name: String,
    kana: String,
    summary: String,
    experience: Experience,
    overview: Vec<Overview>,
    jobs: Vec<Job>,
}

#[derive(Deserialize, Serialize)]
struct Localized {
    ko: String,
    en: String,
    jp: String,
}

#[derive(Deserialize, Serialize)]
struct Project {
    title: Localized,
    description: Vec<Localized>,
    skills: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    site: Option<String>,
}

#[derive(Deserialize, Serialize)]
struct Company {
    name: Localized,
    period: Localized,
    location: Localized,
    role: Localized,
    projects: Vec<Project>,
}

#[derive(Deserialize, Serialize)]
struct SkillGroup {
    name: Localized,
    items: Vec<String>,
}

#[derive(Deserialize, Serialize)]
struct AdditionalExperience {
    period: Localized,
    description: Localized,
}

#[derive(Deserialize, Serialize)]
struct CustomSection {
    label: Localized,
    items: Vec<AdditionalExperience>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Profile {
    first_name: String,
    last_name: String,
    first_name_reading: Localized,
    last_name_reading: Localized,
    job_title: Localized,
    birthday: Localized,
    location: Localized,
    email: String,
    github: String,
    blog: String,
    introduce: Vec<Localized>,
}

#[derive(Deserialize, Serialize)]
struct Seo {
    title: Localized,
    description: Localized,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Labels {
    work_experience: Localized,
    projects: Localized,
    skills: Localized,
    etc: Localized,
}

#[derive(Deserialize, Serialize, Validate)]
#[garde(allow_unvalidated)]
#[serde(rename_all = "camelCase")]
pub struct WebResume {
    profile: Profile,
    seo: Seo,
    labels: Labels,
    work_experiences: Vec<Company>,
    personal_projects: Company,
    skill_groups: Vec<SkillGroup>,
    additional_experiences: Vec<AdditionalExperience>,
    #[serde(default)]
    custom_sections: Vec<CustomSection>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{error::AppError, extract::Reason};

    fn first_field(content: Result<Content>) -> Option<(String, Reason)> {
        match content {
            Err(AppError::ValidationError(invalid)) => invalid.fields.into_iter().map(|field| (field.path, field.reason)).next(),
            _ => None,
        }
    }

    fn career(jobs: &Value) -> Value {
        json!({
            "name": "이름", "kana": "かな", "summary": "요약", "overview": [], "jobs": jobs,
            "experience": { "environments": "", "languages": "", "frameworks": "", "infrastructure": "", "tools": "" },
        })
    }

    #[test]
    fn accepts_content_of_another_type_as_a_change() {
        let cv = career(&json!([]));
        assert!(matches!(Content::read_changed(ResumeType::Web, cv.clone()), Ok(Content::Cv(_))));
        assert!(matches!(Content::read_changed(ResumeType::Cv, cv), Ok(Content::Cv(_))));
    }

    #[test]
    fn compares_what_fits_no_type_with_the_stored_one() {
        let wrong = career(&json!([{ "title": 1 }]));
        for (kind, data, path, reason) in [
            (ResumeType::Cv, wrong.clone(), "data.jobs[0].title", Reason::InvalidType),
            (ResumeType::Web, wrong.clone(), "data.profile", Reason::Required),
            (ResumeType::Resume, wrong, "data.name_furigana", Reason::Required),
            (ResumeType::Resume, json!([]), "data", Reason::InvalidValue),
            (ResumeType::Web, json!("text"), "data", Reason::InvalidType),
        ] {
            assert_eq!(first_field(Content::read_changed(kind, data)), Some((path.to_owned(), reason)));
        }
    }

    #[test]
    fn reads_content_by_the_type_of_the_resume() {
        assert_eq!(first_field(Content::read(ResumeType::Cv, career(&json!([])))), None);
        for (kind, data, path, reason) in [
            (
                ResumeType::Cv,
                career(&json!([{ "title": 1 }])),
                "data.jobs[0].title",
                Reason::InvalidType,
            ),
            (
                ResumeType::Cv,
                career(&json!([{ "title": "" }])),
                "data.jobs[0].period_from",
                Reason::Required,
            ),
            (ResumeType::Resume, career(&json!([])), "data.name_furigana", Reason::Required),
            (
                ResumeType::Web,
                json!({ "profile": {} }),
                "data.profile.firstName",
                Reason::Required,
            ),
            (ResumeType::Web, json!("text"), "data", Reason::InvalidType),
            (ResumeType::Web, Value::Null, "data", Reason::InvalidType),
        ] {
            assert_eq!(first_field(Content::read(kind, data)), Some((path.to_owned(), reason)));
        }
    }
}
