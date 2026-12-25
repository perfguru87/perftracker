//! The passwords of Django: `make_password()` and the validators of `AUTH_PASSWORD_VALIDATORS`
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::sync::LazyLock;

use rand::Rng;
use regex::Regex;

use crate::django;
use crate::entity::user;

const MIN_LENGTH: usize = 8;
const MAX_SIMILARITY: f64 = 0.7;

pub const HELP: [&str; 4] = [
    "Your password can’t be too similar to your other personal information.",
    "Your password must contain at least 8 characters.",
    "Your password can’t be a commonly used password.",
    "Your password can’t be entirely numeric.",
];

/// Random letters and digits
pub fn random_text(len: usize) -> String {
    const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let mut rng = rand::rng();
    (0..len).map(|_| char::from(CHARS[rng.random_range(0..CHARS.len())])).collect()
}

/// Is slow by design, so call it in `spawn_blocking`
pub fn make_password(password: &str) -> String {
    django::encode_password(password, &random_text(22))
}

/// Nobody can sign in with it: it looks like no hash
pub fn unusable_password() -> String {
    format!("!{}", random_text(40))
}

/// False: only a directory can check the password of this user
pub fn has_password(user: &user::Model) -> bool {
    !user.password.is_empty() && !user.password.starts_with('!')
}

/// `EmailValidator`, without the names of hosts that are not Latin
pub fn is_email(text: &str) -> bool {
    static EMAIL: LazyLock<Regex> = LazyLock::new(|| {
        let label = "[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?";
        Regex::new(&format!(
            r"(?i)^[-!#$%&'*+/=?^_`{{}}|~0-9a-z]+(?:\.[-!#$%&'*+/=?^_`{{}}|~0-9a-z]+)*@(?:localhost|(?:{label}\.)+[a-z][a-z0-9-]*[a-z0-9])$"
        ))
        .expect("regex")
    });
    text.len() <= 254 && EMAIL.is_match(text)
}

/// The name of the host has no case
pub fn normalize_email(text: &str) -> String {
    text.rsplit_once('@').map_or_else(|| text.to_owned(), |(name, host)| format!("{name}@{}", host.to_lowercase()))
}

/// What a password must not look like
pub fn about(user: &user::Model) -> [(&'static str, &str); 4] {
    [("username", &user.username), ("first name", &user.first_name), ("last name", &user.last_name), ("email address", &user.email)]
}

/// The list of Django, `common-passwords.txt.gz`
fn is_common(password: &str) -> bool {
    static COMMON: LazyLock<HashSet<String>> = LazyLock::new(|| {
        let mut text = String::new();
        let mut file = flate2::read::GzDecoder::new(&include_bytes!("common-passwords.txt.gz")[..]);
        file.read_to_string(&mut text).expect("the list of the common passwords");
        text.lines().map(|l| l.trim().to_owned()).collect()
    });
    COMMON.contains(password.to_lowercase().trim())
}

/// `SequenceMatcher.quick_ratio()`
fn similarity(a: &str, b: &str) -> f64 {
    let mut chars: HashMap<char, i64> = HashMap::new();
    for c in b.chars() {
        *chars.entry(c).or_default() += 1;
    }
    let mut same = 0;
    for c in a.chars() {
        let left = chars.entry(c).or_default();
        *left -= 1;
        same += i64::from(*left >= 0);
    }
    2.0 * same as f64 / (a.chars().count() + b.chars().count()).max(1) as f64
}

/// `about` is what is known about the user: (the name of the field, its value). Returns what is wrong
pub fn validate(password: &str, about: &[(&str, &str)]) -> Vec<String> {
    let mut ret = vec![];
    let lower = password.to_lowercase();
    let len = lower.chars().count();
    let similar = about.iter().find(|(_, value)| {
        let value = value.to_lowercase();
        let parts = value.split(|c: char| !c.is_alphanumeric() && c != '_').chain([value.as_str()]);
        parts.filter(|p| !p.is_empty()).any(|part| {
            let part_len = part.chars().count();
            let too_short = len >= 10 * part_len && (part_len as f64) < MAX_SIMILARITY / 2.0 * len as f64;
            !too_short && similarity(&lower, part) >= MAX_SIMILARITY
        })
    });
    if let Some((name, _)) = similar {
        ret.push(format!("The password is too similar to the {name}."));
    }
    if password.chars().count() < MIN_LENGTH {
        ret.push(format!("This password is too short. It must contain at least {MIN_LENGTH} characters."));
    }
    if is_common(password) {
        ret.push("This password is too common.".into());
    }
    if !password.is_empty() && password.chars().all(char::is_numeric) {
        ret.push("This password is entirely numeric.".into());
    }
    ret
}

/// `UnicodeUsernameValidator`
pub fn is_username(name: &str) -> bool {
    !name.is_empty() && name.chars().count() <= 150 && name.chars().all(|c| c.is_alphanumeric() || "_.@+-".contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validators() {
        let about = [("username", "alexander"), ("email address", "someone@example.com")];
        let ends = |password: &str| validate(password, &about).iter().map(|e| e.rsplit(' ').next().unwrap().to_owned()).collect::<Vec<_>>();
        assert_eq!(ends("Alexander1"), ["username.", "common."]);
        assert_eq!(ends("someone1"), ["address.", "common."]);
        assert_eq!(ends("password"), ["common."]);
        assert_eq!(ends("4820475"), ["characters.", "numeric."]);
        assert!(ends("correct horse battery").is_empty());
    }

    #[test]
    fn emails() {
        for good in ["a@example.com", "a.b+c@sub.example.co", "a@localhost"] {
            assert!(is_email(good), "{good}");
        }
        for bad in ["", "b", "a@b", "a b@example.com", "a@-example.com", "a@example.com\n"] {
            assert!(!is_email(bad), "{bad}");
        }
        assert_eq!(normalize_email("Me@Example.COM"), "Me@example.com");
    }

    #[test]
    fn usernames() {
        assert!(is_username("a.b+c@d-e_f") && !is_username("a b") && !is_username(""));
    }
}
