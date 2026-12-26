/// The countries that a trip can lead to.
pub const COUNTRY_CODES: [&str; 127] = [
    "KR", "JP", "CN", "TW", "HK", "MO", "MN", "VN", "TH", "SG", "MY", "ID", "PH", "KH", "LA", "MM", "BN", "IN", "NP", "LK", "BD", "PK",
    "MV", "UZ", "KZ", "KG", "GE", "AM", "AZ", "AE", "QA", "SA", "OM", "KW", "BH", "JO", "IL", "LB", "TR", "IR", "GB", "IE", "FR", "DE",
    "NL", "BE", "LU", "CH", "AT", "IT", "ES", "PT", "GR", "MT", "CY", "MC", "CZ", "PL", "HU", "SK", "SI", "HR", "RS", "BA", "AL", "RO",
    "BG", "DK", "SE", "NO", "FI", "IS", "EE", "LV", "LT", "RU", "UA", "BY", "US", "CA", "MX", "BR", "AR", "CL", "PE", "CO", "EC", "UY",
    "BO", "PY", "VE", "CR", "PA", "GT", "CU", "DO", "JM", "BS", "AU", "NZ", "FJ", "PG", "GU", "NC", "PF", "WS", "VU", "EG", "MA", "TN",
    "DZ", "ZA", "KE", "TZ", "ET", "NG", "GH", "SN", "CI", "MU", "SC", "MG", "NA", "BW", "ZW", "UG", "RW",
];

/// The airports that a trip can start from.
pub const AIRPORT_CODES: [&str; 43] = [
    "ICN", "GMP", "PUS", "CJU", "KIX", "ITM", "NRT", "HND", "FUK", "CTS", "NGO", "OKA", "TPE", "HKG", "SIN", "BKK", "DAD", "SGN", "HAN",
    "MNL", "CEB", "DPS", "KUL", "PEK", "PVG", "SYD", "MEL", "LAX", "SFO", "SEA", "JFK", "YVR", "HNL", "GUM", "LHR", "CDG", "FRA", "AMS",
    "FCO", "BCN", "IST", "DXB", "DOH",
];

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::golden;

    #[test]
    fn knows_the_places_of_the_original() {
        let places = golden::cases(include_str!("../../tools/compare/golden/trip/places.json"));
        let expected = [("countries", &COUNTRY_CODES[..]), ("airports", &AIRPORT_CODES)];
        assert_eq!(places, expected.map(|(name, codes)| (json!(name), json!(codes))));
    }
}
