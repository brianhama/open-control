//! Explicitly provisioned local password verification for Director sessions.
//!
//! This is a replacement credential store, not an implementation of the native
//! Identity Agent's database schema or password migration. Passwords are never
//! stored in the database; all records use one fixed PBKDF2-HMAC-SHA256 work
//! factor so an unknown, well-formed username performs the same KDF work.

use crate::backend::{PasswordFailure, PasswordVerifier, Principal};
use base64::{Engine, engine::general_purpose::STANDARD};
use ring::pbkdf2::{self, PBKDF2_HMAC_SHA256};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, error, fmt, num::NonZeroU32};

pub const PASSWORD_ITERATIONS: u32 = 600_000;
pub const MAX_PASSWORD_DATABASE_BYTES: usize = 1024 * 1024;
pub const MAX_PASSWORD_USERS: usize = 128;
pub const MAX_USERNAME_BYTES: usize = 256;
pub const MAX_PASSWORD_BYTES: usize = 1024;
const SALT_BYTES: usize = 16;
const HASH_BYTES: usize = 32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PasswordIdentity {
    pub username: String,
}

/// Borrowed input for explicit credential provisioning. This type deliberately
/// has no Debug or Serialize implementation: plaintext belongs to the caller.
pub struct PasswordUserInput<'a> {
    pub username: &'a str,
    pub password: &'a [u8],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PasswordConfigError {
    InputTooLarge,
    InvalidJson,
    InvalidUserCount,
    InvalidUsername,
    InvalidPassword,
    DuplicateUsername,
    InvalidSalt,
    InvalidPasswordHash,
    InvalidIterations,
    Randomness,
}

impl fmt::Display for PasswordConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::InputTooLarge => "password database exceeds its byte limit",
            Self::InvalidJson => "invalid password database JSON",
            Self::InvalidUserCount => "password database requires between one and 128 users",
            Self::InvalidUsername => "password username is empty, oversized or contains controls",
            Self::InvalidPassword => "password is empty, oversized or not valid UTF-8",
            Self::DuplicateUsername => "password database contains duplicate usernames",
            Self::InvalidSalt => "password salt must be Base64 encoding of 16 bytes",
            Self::InvalidPasswordHash => "password hash must be Base64 encoding of 32 bytes",
            Self::InvalidIterations => "password database has an unsupported PBKDF2 work factor",
            Self::Randomness => "could not obtain randomness for password salt",
        })
    }
}

impl error::Error for PasswordConfigError {}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DatabaseConfig {
    users: Vec<UserConfig>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct UserConfig {
    username: String,
    salt: String,
    iterations: u32,
    password_hash: String,
}

struct PasswordRecord {
    salt: [u8; SALT_BYTES],
    hash: [u8; HASH_BYTES],
}

/// Validated password hashes. Successful password verification authenticates a
/// Director session without granting project-write permission.
pub struct PasswordDatabase {
    users: BTreeMap<String, PasswordRecord>,
}

fn valid_username(username: &str) -> bool {
    !username.is_empty()
        && username.len() <= MAX_USERNAME_BYTES
        && !username.chars().any(char::is_control)
}

fn iterations() -> NonZeroU32 {
    NonZeroU32::new(PASSWORD_ITERATIONS).expect("fixed work factor is nonzero")
}

impl PasswordDatabase {
    /// Parse a bounded, strict JSON document. Unknown fields, duplicate users,
    /// malformed encoded fields and a different work factor are rejected.
    pub fn from_json(bytes: &[u8]) -> Result<Self, PasswordConfigError> {
        if bytes.len() > MAX_PASSWORD_DATABASE_BYTES {
            return Err(PasswordConfigError::InputTooLarge);
        }
        let config: DatabaseConfig =
            serde_json::from_slice(bytes).map_err(|_| PasswordConfigError::InvalidJson)?;
        if config.users.is_empty() || config.users.len() > MAX_PASSWORD_USERS {
            return Err(PasswordConfigError::InvalidUserCount);
        }
        let mut users = BTreeMap::new();
        for user in config.users {
            if !valid_username(&user.username) {
                return Err(PasswordConfigError::InvalidUsername);
            }
            if user.iterations != PASSWORD_ITERATIONS {
                return Err(PasswordConfigError::InvalidIterations);
            }
            let salt = STANDARD
                .decode(&user.salt)
                .ok()
                .and_then(|salt| salt.try_into().ok())
                .ok_or(PasswordConfigError::InvalidSalt)?;
            let hash = STANDARD
                .decode(&user.password_hash)
                .ok()
                .and_then(|hash| hash.try_into().ok())
                .ok_or(PasswordConfigError::InvalidPasswordHash)?;
            let record = PasswordRecord { salt, hash };
            if users.insert(user.username, record).is_some() {
                return Err(PasswordConfigError::DuplicateUsername);
            }
        }
        Ok(Self { users })
    }

    /// Verify exact username/password bytes. Matching is case sensitive and
    /// performs no trimming or Unicode normalization. A failed verification
    /// reveals neither whether the username exists nor a credential value.
    pub fn verify(&self, username: &str, password: &str) -> Option<PasswordIdentity> {
        if !valid_username(username) || password.is_empty() || password.len() > MAX_PASSWORD_BYTES {
            return None;
        }
        let record = self.users.get(username);
        let dummy = PasswordRecord {
            salt: [0; SALT_BYTES],
            hash: [0; HASH_BYTES],
        };
        let candidate = record.unwrap_or(&dummy);
        let verified = pbkdf2::verify(
            PBKDF2_HMAC_SHA256,
            iterations(),
            &candidate.salt,
            password.as_bytes(),
            &candidate.hash,
        )
        .is_ok();
        match (record, verified) {
            (Some(_), true) => Some(PasswordIdentity {
                username: username.to_owned(),
            }),
            _ => None,
        }
    }

    /// Provision a one-user JSON database using a fresh OS-random salt. The
    /// caller owns input and output I/O and should write the result privately.
    /// The returned bytes contain only username and verifier data.
    pub fn create_user_json(
        username: &str,
        password: &[u8],
    ) -> Result<Vec<u8>, PasswordConfigError> {
        Self::create_users_json(&[PasswordUserInput { username, password }])
    }

    /// Provision a complete replacement database from caller-selected users.
    /// Validate every input before deriving any verifier and return one complete
    /// document; this method never mutates an existing credential database.
    pub fn create_users_json(
        users: &[PasswordUserInput<'_>],
    ) -> Result<Vec<u8>, PasswordConfigError> {
        if users.is_empty() || users.len() > MAX_PASSWORD_USERS {
            return Err(PasswordConfigError::InvalidUserCount);
        }
        let mut names = std::collections::BTreeSet::new();
        for user in users {
            if !valid_username(user.username) {
                return Err(PasswordConfigError::InvalidUsername);
            }
            if !names.insert(user.username) {
                return Err(PasswordConfigError::DuplicateUsername);
            }
            if user.password.is_empty()
                || user.password.len() > MAX_PASSWORD_BYTES
                || std::str::from_utf8(user.password).is_err()
            {
                return Err(PasswordConfigError::InvalidPassword);
            }
        }
        let mut config = DatabaseConfig {
            users: Vec::with_capacity(users.len()),
        };
        for user in users {
            let mut salt = [0; SALT_BYTES];
            getrandom::getrandom(&mut salt).map_err(|_| PasswordConfigError::Randomness)?;
            let mut hash = [0; HASH_BYTES];
            pbkdf2::derive(
                PBKDF2_HMAC_SHA256,
                iterations(),
                &salt,
                user.password,
                &mut hash,
            );
            config.users.push(UserConfig {
                username: user.username.to_owned(),
                salt: STANDARD.encode(salt),
                iterations: PASSWORD_ITERATIONS,
                password_hash: STANDARD.encode(hash),
            });
        }
        serde_json::to_vec_pretty(&config).map_err(|_| PasswordConfigError::InvalidJson)
    }
}

impl PasswordVerifier for PasswordDatabase {
    fn verify_password(
        &self,
        username: &str,
        password: &str,
    ) -> Result<Principal, PasswordFailure> {
        self.verify(username, password)
            .map(|identity| Principal {
                name: identity.username,
            })
            .ok_or(PasswordFailure::Rejected)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config_value() -> serde_json::Value {
        serde_json::json!({"users": [{
            "username": "synthetic-user",
            "salt": STANDARD.encode([1; SALT_BYTES]),
            "iterations": PASSWORD_ITERATIONS,
            "password_hash": STANDARD.encode([2; HASH_BYTES])
        }]})
    }

    fn parse_value(value: &serde_json::Value) -> Result<PasswordDatabase, PasswordConfigError> {
        PasswordDatabase::from_json(&serde_json::to_vec(value).unwrap())
    }

    #[test]
    fn provisioning_verifies_only_the_exact_credential_without_project_write() {
        let password = "synthetic-pässword with trailing space ";
        let bytes = PasswordDatabase::create_user_json("User", password.as_bytes()).unwrap();
        assert!(!std::str::from_utf8(&bytes).unwrap().contains(password));
        assert!(
            serde_json::from_slice::<serde_json::Value>(&bytes).unwrap()["users"][0]
                .get("project_write")
                .is_none()
        );
        let database = PasswordDatabase::from_json(&bytes).unwrap();
        assert_eq!(
            database.verify("User", password),
            Some(PasswordIdentity {
                username: "User".into(),
            })
        );
        assert_eq!(database.verify("user", password), None);
        assert_eq!(database.verify("unknown", password), None);
        assert_eq!(database.verify("User", password.trim()), None);
        assert_eq!(database.verify("User", "incorrect"), None);
        assert_eq!(database.verify("User", ""), None);
        assert_eq!(
            database.verify("User", &"x".repeat(MAX_PASSWORD_BYTES + 1)),
            None
        );
        let second = PasswordDatabase::create_user_json("User", password.as_bytes()).unwrap();
        assert_ne!(
            serde_json::from_slice::<serde_json::Value>(&bytes).unwrap()["users"][0]["salt"],
            serde_json::from_slice::<serde_json::Value>(&second).unwrap()["users"][0]["salt"]
        );
        assert_eq!(
            PasswordDatabase::from_json(&second)
                .unwrap()
                .verify("User", password),
            Some(PasswordIdentity {
                username: "User".into(),
            })
        );
    }

    #[test]
    fn verifies_independent_python_hashlib_pbkdf2_sha256_vector() {
        // Independently generated using Python hashlib.pbkdf2_hmac with
        // bytes(range(16)), 600000 iterations and dklen=32.
        let json = serde_json::json!({"users": [{
            "username": "vector-user",
            "salt": "AAECAwQFBgcICQoLDA0ODw==",
            "iterations": PASSWORD_ITERATIONS,
            "password_hash": "uC3QPX4/nOoAAc6oePTl/GKzoPRbZXpseSNi2Qg7Vio="
        }]});
        let database = parse_value(&json).unwrap();
        assert_eq!(
            database.verify_password("vector-user", "synthetic-known-password"),
            Ok(Principal {
                name: "vector-user".into(),
            })
        );
    }

    #[test]
    fn strict_json_rejects_unknown_duplicate_missing_and_malformed_fields() {
        let baseline = config_value();
        assert!(parse_value(&baseline).is_ok());
        let mut value = baseline.clone();
        value["unexpected"] = true.into();
        assert!(matches!(
            parse_value(&value),
            Err(PasswordConfigError::InvalidJson)
        ));
        let mut value = baseline.clone();
        value["users"][0]["password"] = "not-accepted".into();
        assert!(matches!(
            parse_value(&value),
            Err(PasswordConfigError::InvalidJson)
        ));
        let mut value = baseline.clone();
        value["users"][0]["project_write"] = true.into();
        assert!(matches!(
            parse_value(&value),
            Err(PasswordConfigError::InvalidJson)
        ));
        let mut value = baseline.clone();
        value["users"][0]
            .as_object_mut()
            .unwrap()
            .remove("password_hash");
        assert!(matches!(
            parse_value(&value),
            Err(PasswordConfigError::InvalidJson)
        ));
        let mut value = baseline.clone();
        let duplicate = value["users"][0].clone();
        value["users"].as_array_mut().unwrap().push(duplicate);
        assert!(matches!(
            parse_value(&value),
            Err(PasswordConfigError::DuplicateUsername)
        ));
        for (field, bad, expected) in [
            (
                "salt",
                serde_json::json!("invalid-base64"),
                PasswordConfigError::InvalidSalt,
            ),
            (
                "salt",
                serde_json::json!(STANDARD.encode([0; SALT_BYTES - 1])),
                PasswordConfigError::InvalidSalt,
            ),
            (
                "password_hash",
                serde_json::json!(STANDARD.encode([0; HASH_BYTES - 1])),
                PasswordConfigError::InvalidPasswordHash,
            ),
            (
                "iterations",
                serde_json::json!(0),
                PasswordConfigError::InvalidIterations,
            ),
            (
                "iterations",
                serde_json::json!(PASSWORD_ITERATIONS + 1),
                PasswordConfigError::InvalidIterations,
            ),
            (
                "username",
                serde_json::json!(""),
                PasswordConfigError::InvalidUsername,
            ),
            (
                "username",
                serde_json::json!("bad\nname"),
                PasswordConfigError::InvalidUsername,
            ),
        ] {
            let mut value = baseline.clone();
            value["users"][0][field] = bad;
            assert!(matches!(parse_value(&value), Err(error) if error == expected));
        }
        assert!(matches!(
            PasswordDatabase::from_json(br#"{"users":[],"users":[]}"#),
            Err(PasswordConfigError::InvalidJson)
        ));
    }

    #[test]
    fn allocation_and_provisioning_bounds_fail_before_expensive_work() {
        assert!(matches!(
            PasswordDatabase::from_json(&vec![b' '; MAX_PASSWORD_DATABASE_BYTES + 1]),
            Err(PasswordConfigError::InputTooLarge)
        ));
        assert!(matches!(
            parse_value(&serde_json::json!({"users":[]})),
            Err(PasswordConfigError::InvalidUserCount)
        ));
        let user = config_value()["users"][0].clone();
        let too_many = serde_json::json!({"users":vec![user; MAX_PASSWORD_USERS + 1]});
        assert!(matches!(
            parse_value(&too_many),
            Err(PasswordConfigError::InvalidUserCount)
        ));
        for password in [
            &[][..],
            &[0xff][..],
            &vec![b'x'; MAX_PASSWORD_BYTES + 1][..],
        ] {
            assert_eq!(
                PasswordDatabase::create_user_json("User", password),
                Err(PasswordConfigError::InvalidPassword)
            );
        }
        for username in [
            "".to_owned(),
            "x".repeat(MAX_USERNAME_BYTES + 1),
            "bad\0name".into(),
        ] {
            assert_eq!(
                PasswordDatabase::create_user_json(&username, b"synthetic"),
                Err(PasswordConfigError::InvalidUsername)
            );
        }
    }
}
