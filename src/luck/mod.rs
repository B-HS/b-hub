use crate::services::Services;

#[derive(Clone)]
pub struct Luck {
    #[allow(dead_code, reason = "the routes that use this are not written yet")]
    services: Services,
}

impl Luck {
    pub fn new(services: Services) -> Self {
        Self { services }
    }
}
