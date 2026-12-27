//! World clocks: cities by name, each with its Windows time zone (the key
//! under `HKLM\...\Time Zones`, which the shell turns into a local time),
//! and how a clock reads beside your own time.

/// A city: its name, its country, its Windows time zone id.
pub type City = (&'static str, &'static str, &'static str);

pub const CITIES: &[City] = &[
    ("London", "United Kingdom", "GMT Standard Time"),
    ("Dublin", "Ireland", "GMT Standard Time"),
    ("Lisbon", "Portugal", "GMT Standard Time"),
    ("Reykjavik", "Iceland", "Greenwich Standard Time"),
    ("Paris", "France", "Romance Standard Time"),
    ("Madrid", "Spain", "Romance Standard Time"),
    ("Brussels", "Belgium", "Romance Standard Time"),
    ("Copenhagen", "Denmark", "Romance Standard Time"),
    ("Berlin", "Germany", "W. Europe Standard Time"),
    ("Amsterdam", "Netherlands", "W. Europe Standard Time"),
    ("Rome", "Italy", "W. Europe Standard Time"),
    ("Vienna", "Austria", "W. Europe Standard Time"),
    ("Stockholm", "Sweden", "W. Europe Standard Time"),
    ("Oslo", "Norway", "W. Europe Standard Time"),
    ("Zurich", "Switzerland", "W. Europe Standard Time"),
    ("Prague", "Czechia", "Central Europe Standard Time"),
    ("Budapest", "Hungary", "Central Europe Standard Time"),
    ("Warsaw", "Poland", "Central European Standard Time"),
    ("Athens", "Greece", "GTB Standard Time"),
    ("Bucharest", "Romania", "GTB Standard Time"),
    ("Helsinki", "Finland", "FLE Standard Time"),
    ("Kyiv", "Ukraine", "FLE Standard Time"),
    ("Istanbul", "Türkiye", "Turkey Standard Time"),
    ("Moscow", "Russia", "Russian Standard Time"),
    ("Cairo", "Egypt", "Egypt Standard Time"),
    ("Johannesburg", "South Africa", "South Africa Standard Time"),
    ("Lagos", "Nigeria", "W. Central Africa Standard Time"),
    ("Nairobi", "Kenya", "E. Africa Standard Time"),
    ("Jerusalem", "Israel", "Israel Standard Time"),
    ("Beirut", "Lebanon", "Middle East Standard Time"),
    ("Amman", "Jordan", "Jordan Standard Time"),
    ("Damascus", "Syria", "Syria Standard Time"),
    ("Baghdad", "Iraq", "Arabic Standard Time"),
    ("Riyadh", "Saudi Arabia", "Arab Standard Time"),
    ("Doha", "Qatar", "Arab Standard Time"),
    ("Dubai", "United Arab Emirates", "Arabian Standard Time"),
    ("Tehran", "Iran", "Iran Standard Time"),
    ("Karachi", "Pakistan", "Pakistan Standard Time"),
    ("Mumbai", "India", "India Standard Time"),
    ("Delhi", "India", "India Standard Time"),
    ("Bengaluru", "India", "India Standard Time"),
    ("Kathmandu", "Nepal", "Nepal Standard Time"),
    ("Dhaka", "Bangladesh", "Bangladesh Standard Time"),
    ("Bangkok", "Thailand", "SE Asia Standard Time"),
    ("Jakarta", "Indonesia", "SE Asia Standard Time"),
    ("Singapore", "Singapore", "Singapore Standard Time"),
    ("Kuala Lumpur", "Malaysia", "Singapore Standard Time"),
    ("Manila", "Philippines", "Singapore Standard Time"),
    ("Hong Kong", "China", "China Standard Time"),
    ("Beijing", "China", "China Standard Time"),
    ("Shanghai", "China", "China Standard Time"),
    ("Taipei", "Taiwan", "Taipei Standard Time"),
    ("Seoul", "South Korea", "Korea Standard Time"),
    ("Tokyo", "Japan", "Tokyo Standard Time"),
    ("Perth", "Australia", "W. Australia Standard Time"),
    ("Adelaide", "Australia", "Cen. Australia Standard Time"),
    ("Brisbane", "Australia", "E. Australia Standard Time"),
    ("Sydney", "Australia", "AUS Eastern Standard Time"),
    ("Melbourne", "Australia", "AUS Eastern Standard Time"),
    ("Auckland", "New Zealand", "New Zealand Standard Time"),
    ("Honolulu", "United States", "Hawaiian Standard Time"),
    ("Anchorage", "United States", "Alaskan Standard Time"),
    ("Los Angeles", "United States", "Pacific Standard Time"),
    ("San Francisco", "United States", "Pacific Standard Time"),
    ("Seattle", "United States", "Pacific Standard Time"),
    ("Vancouver", "Canada", "Pacific Standard Time"),
    ("Phoenix", "United States", "US Mountain Standard Time"),
    ("Denver", "United States", "Mountain Standard Time"),
    ("Calgary", "Canada", "Mountain Standard Time"),
    ("Chicago", "United States", "Central Standard Time"),
    ("Dallas", "United States", "Central Standard Time"),
    ("Houston", "United States", "Central Standard Time"),
    ("Mexico City", "Mexico", "Central Standard Time (Mexico)"),
    ("New York", "United States", "Eastern Standard Time"),
    ("Washington", "United States", "Eastern Standard Time"),
    ("Boston", "United States", "Eastern Standard Time"),
    ("Miami", "United States", "Eastern Standard Time"),
    ("Atlanta", "United States", "Eastern Standard Time"),
    ("Toronto", "Canada", "Eastern Standard Time"),
    ("Montreal", "Canada", "Eastern Standard Time"),
    ("Halifax", "Canada", "Atlantic Standard Time"),
    ("St. John's", "Canada", "Newfoundland Standard Time"),
    ("Bogotá", "Colombia", "SA Pacific Standard Time"),
    ("Lima", "Peru", "SA Pacific Standard Time"),
    ("Caracas", "Venezuela", "Venezuela Standard Time"),
    ("Santiago", "Chile", "Pacific SA Standard Time"),
    ("São Paulo", "Brazil", "E. South America Standard Time"),
    ("Rio de Janeiro", "Brazil", "E. South America Standard Time"),
    ("Buenos Aires", "Argentina", "Argentina Standard Time"),
    ("UTC", "Coordinated Universal Time", "UTC"),
];

/// The clocks shown when none are set.
pub const DEFAULT: &str = "London; New York; Tokyo";

/// Folds accents and case so "sao paulo" finds São Paulo.
fn fold(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'Á' | 'À' | 'Â' | 'Ä' | 'Ã' => 'a',
            'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ì' | 'Î' | 'Ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'Ó' | 'Ò' | 'Ô' | 'Ö' | 'Õ' => 'o',
            'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Ù' | 'Û' | 'Ü' => 'u',
            'ç' | 'Ç' => 'c',
            'ñ' | 'Ñ' => 'n',
            c => c.to_ascii_lowercase(),
        })
        .filter(|c| c.is_alphanumeric() || *c == ' ')
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// A city by its name (any case, accents optional), else the first whose
/// name starts with it.
pub fn find(name: &str) -> Option<&'static City> {
    let q = fold(name);
    if q.is_empty() {
        return None;
    }
    CITIES.iter().find(|c| fold(c.0) == q).or_else(|| CITIES.iter().find(|c| fold(c.0).starts_with(&q)))
}

/// A clock to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clock {
    pub label: String,
    /// The Windows time zone id.
    pub zone: String,
}

/// Clocks from the config's list: "London; New York; Tokyo". An entry may
/// name its zone itself ("Home = Pacific Standard Time"). Unknown cities
/// are left out (and listed in the second value).
pub fn parse_list(s: &str) -> (Vec<Clock>, Vec<String>) {
    let mut clocks = Vec::new();
    let mut unknown = Vec::new();
    for part in s.split([';', '\n']).map(str::trim).filter(|p| !p.is_empty()) {
        if let Some((label, zone)) = part.split_once('=') {
            let (label, zone) = (label.trim(), zone.trim());
            if !label.is_empty() && !zone.is_empty() {
                clocks.push(Clock { label: label.to_string(), zone: zone.to_string() });
                continue;
            }
        }
        match find(part) {
            Some(c) => clocks.push(Clock { label: c.0.to_string(), zone: c.2.to_string() }),
            None => unknown.push(part.to_string()),
        }
    }
    (clocks, unknown)
}

/// How a clock stands to your own: "Same time", "+8h", "−5h 30m".
pub fn offset_text(minutes: i32) -> String {
    if minutes == 0 {
        return crate::i18n::tr("Same time").into();
    }
    let sign = if minutes > 0 { "+" } else { "\u{2212}" };
    let m = minutes.unsigned_abs();
    match (m / 60, m % 60) {
        (h, 0) => format!("{sign}{h}h"),
        (0, mm) => format!("{sign}{mm}m"),
        (h, mm) => format!("{sign}{h}h {mm}m"),
    }
}

/// Its day beside yours: "Today", "Tomorrow", "Yesterday".
pub fn day_word(days: i32) -> &'static str {
    crate::i18n::tr(match days.signum() {
        1 => "Tomorrow",
        -1 => "Yesterday",
        _ => "Today",
    })
}

/// Night there (for a moon instead of a sun).
pub fn is_night(hour: u32) -> bool {
    !(6..19).contains(&hour)
}

/// The hands of a clock face, in degrees clockwise from twelve: hour,
/// minute, second.
pub fn hands(hour: u32, minute: u32, second: u32) -> (f32, f32, f32) {
    let s = second as f32 * 6.0;
    let m = minute as f32 * 6.0 + second as f32 * 0.1;
    let h = (hour % 12) as f32 * 30.0 + minute as f32 * 0.5;
    (h, m, s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_cities() {
        assert_eq!(find("tokyo").unwrap().2, "Tokyo Standard Time");
        assert_eq!(find("Sao Paulo").unwrap().0, "São Paulo");
        assert_eq!(find("  new   york ").unwrap().2, "Eastern Standard Time");
        assert_eq!(find("Syd").unwrap().0, "Sydney");
        assert!(find("Atlantis").is_none());
        assert!(find("").is_none());
        // Every zone id is a real-looking Windows id, and names are unique.
        let mut names: Vec<_> = CITIES.iter().map(|c| fold(c.0)).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), CITIES.len());
        assert!(CITIES.iter().all(|c| c.2 == "UTC" || c.2.contains("Time")));
    }

    #[test]
    fn parses_the_list() {
        let (c, bad) = parse_list("London; tokyo ;Atlantis;\nHome = Pacific Standard Time;;");
        assert_eq!(c.len(), 3);
        assert_eq!(c[1], Clock { label: "Tokyo".into(), zone: "Tokyo Standard Time".into() });
        assert_eq!(c[2].label, "Home");
        assert_eq!(bad, vec!["Atlantis".to_string()]);
        assert_eq!(parse_list(DEFAULT).0.len(), 3);
    }

    #[test]
    fn reads_beside_yours() {
        assert_eq!(offset_text(0), "Same time");
        assert_eq!(offset_text(480), "+8h");
        assert_eq!(offset_text(-330), "\u{2212}5h 30m");
        assert_eq!(offset_text(45), "+45m");
        assert_eq!(day_word(1), "Tomorrow");
        assert_eq!(day_word(-1), "Yesterday");
        assert_eq!(day_word(0), "Today");
        assert!(is_night(23) && is_night(3) && !is_night(12));
        assert_eq!(hands(3, 0, 0), (90.0, 0.0, 0.0));
        assert_eq!(hands(15, 30, 30), (105.0, 183.0, 180.0));
    }
}
