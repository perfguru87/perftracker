# An OpenLDAP for the tests of the login, crates/perftracker-server/tests/e2e/ldap.rs
FROM debian:trixie-slim

RUN echo "slapd slapd/no_configuration boolean true" | debconf-set-selections \
    && apt-get update && apt-get install -y --no-install-recommends slapd ldap-utils openssl && rm -rf /var/lib/apt/lists/*

COPY slapd.conf base.ldif /etc/ldap/
RUN mkdir -p /certs /run/slapd && cd /certs \
    && openssl req -x509 -newkey rsa:2048 -nodes -days 36500 -subj "/CN=The CA of the tests" -keyout ca.key -out ca.crt \
    && openssl req -newkey rsa:2048 -nodes -subj "/CN=ldap" -keyout ldap.key -out ldap.csr \
    && printf 'subjectAltName=DNS:ldap,DNS:localhost\nbasicConstraints=CA:FALSE' > ext \
    && openssl x509 -req -in ldap.csr -CA ca.crt -CAkey ca.key -CAcreateserial -days 36500 -extfile ext -out ldap.crt \
    && slapadd -f /etc/ldap/slapd.conf -l /etc/ldap/base.ldif

EXPOSE 389 636
HEALTHCHECK --interval=2s --timeout=2s --start-period=20s --start-interval=0.5s \
    CMD ldapwhoami -x -H ldap://localhost -D cn=admin,dc=example,dc=org -w admin
# The tests take the certificate of the CA from the volume /shared
CMD ["sh", "-c", "mkdir -p /shared && cp /certs/ca.crt /shared/ && exec slapd -f /etc/ldap/slapd.conf -h 'ldap:/// ldaps:///' -d 0"]
