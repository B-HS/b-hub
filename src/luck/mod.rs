use crate::services::Services;

#[derive(Clone)]
#[allow(dead_code, reason = "the routes that use these are not written yet")]
pub struct Luck {
    services: Services,
}

impl Luck {
    pub fn new(services: Services) -> Self {
        Self { services }
    }
}
