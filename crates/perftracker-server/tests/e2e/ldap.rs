//! The login with a password from a directory. It needs a real `OpenLDAP`, see `docker-compose.test.yml`:
//! `TEST_LDAP` is its host, its administrator is `cn=admin,dc=example,dc=org` with the password `admin`.
//! `TEST_LDAP_CA` is the file with the certificate of its CA, for the encrypted connections
use ldap3::{LdapConn, Scope};

use crate::common::*;

const ADMIN: &str = "cn=admin,dc=example,dc=org";

/// The users of one test
struct Directory {
    host: String,
    base: String,
    connection: LdapConn,
}

impl Directory {
    /// None: there is no directory to test with
    fn new() -> Option<Directory> {
        let Some(host) = std::env::var("TEST_LDAP").ok().filter(|h| !h.is_empty()) else {
            eprintln!("SKIPPED: there is no TEST_LDAP");
            return None;
        };
        let mut connection = LdapConn::new(&format!("ldap://{host}")).unwrap();
        connection.simple_bind(ADMIN, "admin").unwrap().success().unwrap();
        let name = format!("test{}", uuid::Uuid::new_v4().simple());
        let base = format!("ou={name},dc=example,dc=org");
        let class = ["organizationalUnit"];
        connection.add(&base, vec![("objectClass", class.into()), ("ou", [name.as_str()].into())]).unwrap().success().unwrap();
        let mut ret = Directory { host, base, connection };
        ret.add("bob", "Bob-password", "bob@example.com");
        Some(ret)
    }
    fn add(&mut self, name: &str, password: &str, mail: &str) {
        let dn = format!("uid={},{}", ldap3::dn_escape(name), self.base);
        let class = ["inetOrgPerson"];
        let fields = vec![
            ("objectClass", class.into()),
            ("uid", [name].into()),
            ("cn", ["x"].into()),
            ("sn", ["Семёнов"].into()),
            ("givenName", ["Bob"].into()),
            ("mail", [mail].into()),
            ("userPassword", [password].into()),
        ];
        self.connection.add(&dn, fields).unwrap().success().unwrap();
    }
    fn server(&self, env: &[(&str, &str)]) -> T {
        T::with(&self.env(env))
    }
    fn env<'a>(&'a self, more: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
        let mut env = vec![
            ("AUTH_LDAP_BIND_DN", ADMIN),
            ("AUTH_LDAP_BIND_PASSWORD", "admin"),
            ("AUTH_LDAP_USER_SEARCH_BASE", self.base.as_str()),
            ("AUTH_LDAP_USER_SEARCH_FILTER", "(uid=%(user)s)"),
        ];
        env.extend(more);
        env
    }
    fn uri(&self) -> String {
        format!("ldap://{}", self.host)
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        let found = self.connection.search(&self.base, Scope::Subtree, "(objectClass=*)", ["1.1"]).and_then(ldap3::SearchResult::success);
        for entry in found.map(|f| f.0).unwrap_or_default().into_iter().rev() {
            _ = self.connection.delete(&ldap3::SearchEntry::construct(entry).dn);
        }
    }
}

fn users(t: &T) -> Value {
    t.sql("SELECT username, first_name, last_name, email FROM auth_user ORDER BY id")
}

#[test]
fn login() {
    let Some(mut d) = Directory::new() else { return };
    let uri = d.uri();
    let t = d.server(&[("AUTH_LDAP_SERVER_URI", &uri)]);
    for (name, password) in [
        ("bob", "wrong"),
        ("bob", ""),
        ("nobody", "Bob-password"),
        ("", "Bob-password"),
        ("*", "Bob-password"),
        ("b*", "Bob-password"),
        ("bob)(uid=*", "Bob-password"),
        ("bob\0", "Bob-password"),
    ] {
        let status = t.sign_in(name, password).status;
        assert!([400, 401].contains(&status), "{name}: {status}");
    }
    eq!(users(&t), []);
    // The first login creates the user, in any case of the letters the same one
    for name in ["bob", "BOB", " Bob "] {
        eq!(t.sign_in(name, "Bob-password").ok().json(), {"is_authenticated": true, "username": "bob"});
    }
    eq!(users(&t), [["bob", "Bob", "Семёнов", "bob@example.com"]]);
    let flags = "SELECT CASE WHEN is_staff OR is_superuser THEN 1 ELSE 0 END, substr(password, 1, 1) FROM auth_user";
    eq!(t.sql(flags), [[0, "!"]]);
    // A change in the directory gets here with the next login
    let dn = format!("uid=bob,{}", d.base);
    d.connection.modify(&dn, vec![ldap3::Mod::Replace("mail", ["new@example.com"].into())]).unwrap().success().unwrap();
    t.sign_in("bob", "Bob-password").ok();
    eq!(users(&t)[0][3], "new@example.com");
    // The user can edit now
    let job = t.job(json!({}));
    t.patch(&format!("/job/{job}"), json!({"title": "By Bob"})).ok();
    // The admin site is only for those who have the rights there
    let web = t.browser();
    let sign_in = || web.form("!/admin/login/", &[("username", "bob"), ("password", "Bob-password")]);
    sign_in().ok().has("for a staff account");
    t.exec("UPDATE auth_user SET is_staff = true");
    sign_in().is(302);
    web.get("!/admin/").ok().has("Site administration");
    // Nobody signs in with a disabled user
    t.exec("UPDATE auth_user SET is_active = false");
    t.sign_in("bob", "Bob-password").is(401);
    std::thread::sleep(std::time::Duration::from_millis(300)); // it is written in the background
    assert!(!t.log().contains("Bob-password"));
}

#[test]
fn local_users_do_not_need_the_directory() {
    let Some(d) = Directory::new() else { return };
    let t = d.server(&[("AUTH_LDAP_SERVER_URI", "ldap://127.0.0.1:1")]);
    t.login();
    t.sign_in("bob", "Bob-password").is(401);
    t.wait_log("can't check a password in the directory ldap://127.0.0.1:1");
}

#[test]
fn a_local_administrator_is_not_the_one_from_the_directory() {
    let Some(d) = Directory::new() else { return };
    let uri = d.uri();
    let t = d.server(&[("AUTH_LDAP_SERVER_URI", &uri)]);
    t.add_user("Bob", json!({"is_staff": true, "is_superuser": true, "email": "local@example.com"}));
    let web = t.browser();
    web.sign_in("bob", "Bob-password").is(401);
    web.form("!/admin/login/", &[("username", "bob"), ("password", "Bob-password")]).ok().has("for a staff account");
    t.wait_log("'Bob' is an administrator with a local password");
    eq!(users(&t), [["Bob", "", "", "local@example.com"]]);
    t.browser().sign_in("Bob", PASSWORD).ok();
    // They are the same person
    t.run(&["changepassword", "--unusable", "Bob"]);
    web.form("!/admin/login/", &[("username", "bob"), ("password", "Bob-password")]).is(302);
    t.browser().sign_in("Bob", PASSWORD).is(401);
    // Without the rights the name is enough, as before
    t.exec("UPDATE auth_user SET is_staff = false, is_superuser = false, password = 'pbkdf2_sha256$1$salt$x'");
    t.sign_in("bob", "Bob-password").ok();
}

#[test]
fn unusual_names() {
    let Some(mut d) = Directory::new() else { return };
    let uri = d.uri();
    for name in ["o.brien+qa@example.com", "жанна", "with space", "a,b=c"] {
        d.add(name, "Pass-1", "x@example.com");
    }
    let mut t = d.server(&[("AUTH_LDAP_SERVER_URI", &uri)]);
    let template = format!("uid=%(user)s,{}", d.base);
    for _ in 0..2 {
        for name in ["o.brien+qa@example.com", "жанна"] {
            eq!(t.sign_in(name, "Pass-1").ok().json()["username"], name);
        }
        for name in ["with space", "a,b=c"] {
            t.sign_in(name, "Pass-1").is(401); // the names of the users here can't have them
        }
        eq!(users(&t).as_array().unwrap().len(), 2);
        // The same without a search
        t.start(&d.env(&[("AUTH_LDAP_SERVER_URI", &uri), ("AUTH_LDAP_USER_DN_TEMPLATE", &template), ("AUTH_LDAP_BIND_DN", "")]));
    }
    t.sign_in("bob", "wrong").is(401);
}

#[test]
fn only_some_users() {
    let Some(mut d) = Directory::new() else { return };
    let uri = d.uri();
    d.add("alice", "Pass-1", "alice@other.org");
    let t = d.server(&[("AUTH_LDAP_SERVER_URI", &uri), ("AUTH_LDAP_USER_SEARCH_FILTER", "(&(uid=%(user)s)(mail=*@example.com))")]);
    t.sign_in("bob", "Bob-password").ok();
    t.sign_in("alice", "Pass-1").is(401);
    // Two users with one name are nobody
    d.add("bob2", "Pass-1", "bob@example.com");
    let t = d.server(&[("AUTH_LDAP_SERVER_URI", &uri), ("AUTH_LDAP_USER_SEARCH_FILTER", "(mail=%(user)s)")]);
    t.sign_in("alice@other.org", "Pass-1").ok();
    t.sign_in("bob@example.com", "Bob-password").is(401);
    t.wait_log("the search has found 2 users with one name");
}

#[test]
fn encrypted_connections() {
    let Some(d) = Directory::new() else { return };
    let Some(ca) = std::env::var("TEST_LDAP_CA").ok().filter(|p| !p.is_empty()) else {
        eprintln!("SKIPPED: there is no TEST_LDAP_CA");
        return;
    };
    let name = d.host.split(':').next().unwrap();
    let port = std::env::var("TEST_LDAPS_PORT").unwrap_or("636".into());
    let (plain, tls) = (d.uri(), format!("ldaps://{name}:{port}"));
    for (uri, start_tls) in [(&tls, "false"), (&plain, "true")] {
        let env = d.env(&[("AUTH_LDAP_SERVER_URI", uri), ("AUTH_LDAP_START_TLS", start_tls), ("SSL_CERT_FILE", &ca)]);
        let mut t = T::with(&env);
        t.sign_in("bob", "Bob-password").ok();
        t.sign_in("bob", "wrong").is(401);
        // An unknown certificate: the password must not be sent
        let env = d.env(&[("AUTH_LDAP_SERVER_URI", uri), ("AUTH_LDAP_START_TLS", start_tls)]);
        t.start(&env);
        t.sign_in("bob", "Bob-password").is(401);
        t.wait_log("can't check a password in the directory");
    }
}

/// The settings come from the variables as they are
#[test]
fn settings() {
    let Some(mut d) = Directory::new() else { return };
    let (uri, password) = (d.uri(), "a$b#c \"d\\e ${HOME} é");
    d.add("service", password, "x@example.com");
    let dn = format!("uid=service,{}", d.base);
    let t = d.server(&[("AUTH_LDAP_SERVER_URI", &uri), ("AUTH_LDAP_BIND_DN", &dn), ("AUTH_LDAP_BIND_PASSWORD", password)]);
    t.sign_in("bob", "Bob-password").ok();
}

/// As in `docker-compose.yml` with the minimum of the settings: the others are empty
#[test]
fn default_filter() {
    let Some(mut d) = Directory::new() else { return };
    let uri = d.uri();
    // The attribute is only in Active Directory, so this class is in the schema of the tests
    let dn = format!("cn=John,{}", d.base);
    let fields = vec![
        ("objectClass", ["inetOrgPerson", "adUser"].into()),
        ("sAMAccountName", ["John.Doe"].into()),
        ("sn", ["Doe"].into()),
        ("userPassword", ["Pass-1"].into()),
    ];
    d.connection.add(&dn, fields).unwrap().success().unwrap();
    let t = d.server(&[
        ("AUTH_LDAP_SERVER_URI", &uri),
        ("AUTH_LDAP_USER_SEARCH_FILTER", ""),
        ("AUTH_LDAP_START_TLS", ""),
        ("AUTH_LDAP_USER_DN_TEMPLATE", ""),
    ]);
    eq!(t.sign_in("john.doe", "Pass-1").ok().json()["username"], "john.doe");
    eq!(users(&t), [["john.doe", "", "Doe", ""]]);
}
