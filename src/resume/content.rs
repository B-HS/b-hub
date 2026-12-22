use garde::Validate;
use serde::{Deserialize, Serialize};

/// What a resume contains, depending on its type.
#[derive(Deserialize, Serialize)]
#[serde(tag = "type", content = "data", rename_all = "lowercase")]
pub enum TypedContent {
    Resume(Box<JapaneseResume>),
    Cv(Box<CareerHistory>),
    Web(Box<WebResume>),
}

/// The same contents without the type, as sent when updating.
#[derive(Deserialize, Serialize)]
#[serde(untagged)]
pub enum Content {
    Resume(Box<JapaneseResume>),
    Cv(Box<CareerHistory>),
    Web(Box<WebResume>),
}

impl TypedContent {
    pub fn into_parts(self) -> (&'static str, Content) {
        match self {
            Self::Resume(content) => ("resume", Content::Resume(content)),
            Self::Cv(content) => ("cv", Content::Cv(content)),
            Self::Web(content) => ("web", Content::Web(content)),
        }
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

#[derive(Deserialize, Serialize)]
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

#[derive(Deserialize, Serialize)]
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
