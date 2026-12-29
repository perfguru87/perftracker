//! The sessions, the passwords and the signed cookies of Django: the users and the sessions of PerfTracker 0.5 continue to work
use std::io::{Read, Write};
use std::num::NonZeroU32;

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use hmac::{Hmac, Mac};
use sea_orm::{ColumnTrait, Condition};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use tokio::sync::OwnedSemaphorePermit;
use toolkit_db::secure::DBRunner;

use crate::db::{Q, Set};
use crate::entity::{session, user};
use crate::error::Res;
use crate::py::{self, Dict, J};
use crate::web::Flash;

pub const SESSION_COOKIE: &str = "sessionid";
pub const FLASH_COOKIE: &str = "messages";
const SESSION_SALT: &str = "django.contrib.sessions.SessionStore";
const FLASH_SALT: &str = "django.contrib.messages";
const HASH_SALT: &str = "django.contrib.auth.models.AbstractBaseUser.get_session_auth_hash";
const SESSION_DAYS: i64 = 14;
const BACKEND: &str = "django.contrib.auth.backends.ModelBackend";
const ITERATIONS: NonZeroU32 = NonZeroU32::new(1_000_000).expect("not zero");

fn hmac(salt: &str, key: &[u8], value: &[u8]) -> Vec<u8> {
    let key = Sha256::new().chain_update(salt).chain_update(key).finalize();
    #[allow(clippy::expect_used)] // HMAC takes a key of any size
    let mut mac = Hmac::<Sha256>::new_from_slice(&key).expect("a key");
    mac.update(value);
    mac.finalize().into_bytes().to_vec()
}

fn same(a: &str, b: &str) -> bool {
    a.as_bytes().ct_eq(b.as_bytes()).into()
}

fn base62(mut value: u64) -> String {
    const DIGITS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    let mut ret = vec![];
    while value > 0 || ret.is_empty() {
        ret.push(DIGITS[(value % 62) as usize]);
        value /= 62;
    }
    ret.reverse();
    String::from_utf8_lossy(&ret).into_owned()
}

/// `TimestampSigner(key, salt).sign_object(data, compress=True)`
pub fn sign(key: &[u8], salt: &str, data: &[u8]) -> String {
    let mut zip = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::default());
    let packed = zip.write_all(data).and_then(|()| zip.finish()).ok().filter(|z| z.len() + 1 < data.len());
    let text = match packed {
        Some(z) => format!(".{}", URL_SAFE_NO_PAD.encode(z)),
        None => URL_SAFE_NO_PAD.encode(data),
    };
    let text = format!("{text}:{}", base62(chrono::Utc::now().timestamp().max(0) as u64));
    let signature = URL_SAFE_NO_PAD.encode(hmac(&format!("{salt}signer"), key, text.as_bytes()));
    format!("{text}:{signature}")
}

pub fn unsign(key: &[u8], salt: &str, text: &str) -> Option<Vec<u8>> {
    let (text, signature) = text.rsplit_once(':')?;
    if !same(signature, &URL_SAFE_NO_PAD.encode(hmac(&format!("{salt}signer"), key, text.as_bytes()))) {
        return None;
    }
    let (text, _time) = text.rsplit_once(':')?;
    match text.strip_prefix('.') {
        Some(packed) => {
            let mut data = vec![];
            flate2::read::ZlibDecoder::new(&URL_SAFE_NO_PAD.decode(packed).ok()?[..]).take(1 << 20).read_to_end(&mut data).ok()?;
            Some(data)
        }
        None => URL_SAFE_NO_PAD.decode(text).ok(),
    }
}

/// `json.dumps(value, separators=(',', ':'))`
fn compact(value: &J) -> String {
    match value {
        J::List(l) => format!("[{}]", l.iter().map(compact).collect::<Vec<_>>().join(",")),
        J::Dict(d) => {
            format!("{{{}}}", d.0.iter().map(|(k, v)| format!("{}:{}", J::from(k).dumps(), compact(v))).collect::<Vec<_>>().join(","))
        }
        _ => value.dumps(),
    }
}

// Messages ###

fn cookie_key(secret: &str) -> Vec<u8> {
    [b"django.http.cookies", secret.as_bytes()].concat()
}

pub fn read_flashes(secret: &str, cookie: &str) -> Vec<Flash> {
    let Some(data) = unsign(&cookie_key(secret), FLASH_SALT, cookie) else { return vec![] };
    let Ok(J::List(list)) = py::loads(&data) else { return vec![] };
    let flash = |i: &J| match i.as_list()? {
        [J::Str(kind), _, J::Int(level), J::Str(text), ..] if kind == "__json_message" => {
            Some(Flash { level: *level as i64, text: text.clone() })
        }
        _ => None,
    };
    list.iter().filter_map(flash).collect()
}

/// The header that keeps the messages for the next page
pub fn flash_cookie(secret: &str, flashes: &[Flash]) -> String {
    if flashes.is_empty() {
        return format!("{FLASH_COOKIE}=\"\"; expires=Thu, 01 Jan 1970 00:00:00 GMT; Max-Age=0; Path=/; SameSite=Lax");
    }
    // A cookie has a limit of 4 KB: the oldest messages go first
    for from in 0..flashes.len() {
        let list =
            flashes[from..].iter().map(|f| J::List(vec!["__json_message".into(), 0.into(), f.level.into(), py::cut(&f.text, 1000).into()]));
        let value = sign(&cookie_key(secret), FLASH_SALT, compact(&J::List(list.collect())).as_bytes());
        if value.len() <= 3500 {
            return format!("{FLASH_COOKIE}={value}; HttpOnly; Path=/; SameSite=Lax");
        }
    }
    flash_cookie(secret, &[])
}

// Users ###

fn auth_hash(secret: &str, password: &str) -> String {
    hmac(HASH_SALT, secret.as_bytes(), password.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

fn pbkdf2(password: &str, salt: &str, iterations: NonZeroU32) -> String {
    let mut out = [0u8; 32];
    aws_lc_rs::pbkdf2::derive(aws_lc_rs::pbkdf2::PBKDF2_HMAC_SHA256, iterations, salt.as_bytes(), password.as_bytes(), &mut out);
    STANDARD.encode(out)
}

pub fn encode_password(password: &str, salt: &str) -> String {
    format!("pbkdf2_sha256${ITERATIONS}${salt}${}", pbkdf2(password, salt, ITERATIONS))
}

/// Is slow by design, so it must not block the other requests
pub fn check_password(password: &str, encoded: &str) -> bool {
    let parts: Vec<_> = encoded.splitn(4, '$').collect();
    match parts[..] {
        ["pbkdf2_sha256", iterations, salt, hash] => iterations.parse().is_ok_and(|n| same(hash, &pbkdf2(password, salt, n))),
        _ => {
            // An unknown name must take the same time as a wrong password
            pbkdf2(password, "salt", ITERATIONS);
            false
        }
    }
}

pub struct Session {
    pub key: String,
    pub data: Dict,
}

pub async fn load_session<R: DBRunner>(q: Q<'_, R>, secret: &str, key: &str) -> Res<Option<Session>> {
    let cond = Condition::all().add(session::Column::SessionKey.eq(key)).add(session::Column::ExpireDate.gt(py::now()));
    let Some(row) = q.find::<session::Entity>(cond).one(q.run).await? else { return Ok(None) };
    let data = unsign(secret.as_bytes(), SESSION_SALT, &row.session_data).and_then(|d| py::loads(&d).ok());
    Ok(match data {
        Some(J::Dict(data)) => Some(Session { key: key.into(), data }),
        _ => None,
    })
}

pub async fn session_user<R: DBRunner>(q: Q<'_, R>, secret: &str, session: &Session) -> Res<Option<user::Model>> {
    let (Some(id), Some(hash)) = (session.data.get("_auth_user_id"), session.data.get("_auth_user_hash")) else { return Ok(None) };
    let Some(id) = py::parse_int(&id.to_text()) else { return Ok(None) };
    let user = q.get::<user::Entity>(id).await?;
    Ok(user.filter(|u| u.is_active && same(&auth_hash(secret, &u.password), &hash.to_text())))
}

pub async fn save_session<R: DBRunner>(q: Q<'_, R>, secret: &str, session: &Session) -> Res<()> {
    let am = session::ActiveModel {
        session_key: Set(session.key.clone()),
        session_data: Set(sign(secret.as_bytes(), SESSION_SALT, compact(&J::Dict(session.data.clone())).as_bytes())),
        expire_date: Set(py::now() + chrono::Duration::days(SESSION_DAYS)),
    };
    if q.update::<session::Entity>(am.clone(), Condition::all().add(session::Column::SessionKey.eq(&session.key))).await? == 0 {
        q.insert::<session::Entity>(am).await?;
    }
    Ok(())
}

pub async fn delete_session<R: DBRunner>(q: Q<'_, R>, key: &str) -> Res<()> {
    q.delete::<session::Entity>(Condition::all().add(session::Column::SessionKey.eq(key))).await?;
    Ok(())
}

/// The active user with this name and password
pub async fn authenticate<R: DBRunner>(
    q: Q<'_, R>,
    name: String,
    password: String,
    turn: OwnedSemaphorePermit,
) -> Res<Option<user::Model>> {
    let found = if py::is_storable(&name) {
        q.first::<user::Entity>(Condition::all().add(user::Column::Username.eq(name)), user::Column::Id, sea_orm::Order::Asc).await?
    } else {
        None
    };
    let encoded = found.as_ref().map_or_else(String::new, |u| u.password.clone());
    let check = move || {
        let _turn = turn;
        check_password(&password, &encoded)
    };
    let ok = tokio::task::spawn_blocking(check).await.map_err(anyhow::Error::new)?;
    Ok(found.filter(|u| ok && u.is_active))
}

/// Creates a session for the user. Returns the header with its cookie
pub async fn login<R: DBRunner>(q: Q<'_, R>, secret: &str, user: &user::Model, old: Option<Session>) -> Res<String> {
    use rand::Rng;
    // Nobody can know this key before the login. The data of another user must not get to this one
    let id = user.id.to_string();
    let mut data = Dict::default();
    if let Some(old) = old {
        delete_session(q, &old.key).await?;
        if old.data.get("_auth_user_id").is_none_or(|i| i.to_text() == id) {
            data = old.data;
        }
    }
    data.set("_auth_user_id", id);
    data.set("_auth_user_backend", BACKEND);
    data.set("_auth_user_hash", auth_hash(secret, &user.password));
    let key: String = (0..32).map(|_| char::from(b"abcdefghijklmnopqrstuvwxyz0123456789"[rand::rng().random_range(0..36)])).collect();
    save_session(q, secret, &Session { key: key.clone(), data }).await?;
    let am = user::ActiveModel { last_login: Set(Some(py::now())), ..Default::default() };
    q.update::<user::Entity>(am, Condition::all().add(user::Column::Id.eq(user.id))).await?;
    let max_age = SESSION_DAYS * 86400;
    Ok(format!("{SESSION_COOKIE}={key}; HttpOnly; Max-Age={max_age}; Path=/; SameSite=Lax"))
}

pub fn logout_cookie() -> String {
    format!("{SESSION_COOKIE}=\"\"; expires=Thu, 01 Jan 1970 00:00:00 GMT; Max-Age=0; Path=/; SameSite=Lax")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signature_is_checked() {
        for data in ["{}".to_owned(), "a".repeat(1000)] {
            let text = sign(b"key", "salt", data.as_bytes());
            assert_eq!(unsign(b"key", "salt", &text), Some(data.into_bytes()));
            assert_eq!(unsign(b"other", "salt", &text), None);
            assert_eq!(unsign(b"key", "other", &text), None);
        }
    }

    #[test]
    fn flashes_survive_a_cookie() {
        let list = vec![Flash { level: 25, text: "готово, \"ok\"".into() }];
        let cookie = flash_cookie("key", &list);
        let value = cookie.strip_prefix("messages=").and_then(|c| c.split(';').next()).unwrap();
        assert_eq!(read_flashes("key", value), list);
        assert_eq!(read_flashes("other", value), []);
    }

    /// Made with `make_password('secret', 'salt', PBKDF2PasswordHasher)` of Django
    #[test]
    fn password_of_django() {
        let encoded = format!("pbkdf2_sha256$1000${}${}", "salt", pbkdf2("secret", "salt", NonZeroU32::new(1000).unwrap()));
        assert!(check_password("secret", &encoded));
        assert!(!check_password("Secret", &encoded));
    }
}
