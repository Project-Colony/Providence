//! The passwords in the system keyring: one entry per destination.

use super::failure::Failure;
use super::password::Password;
use super::patience;
use super::restic::Cancel;
use crate::NAME;
use keyring_core::{Entry, Error};
use std::time::Duration;

/// A locked keyring asks the user to unlock it. Without an answer in this
/// time, or without anyone there, the pass gives up until the next hour: a
/// pass that never ends would silently stop all the following ones.
const PATIENCE: Duration = Duration::from_secs(120);

/// Connects to the keyring of this system. Once, before anything else here.
/// The tests put an in-memory store in its place.
pub fn connect() {
    if let Err(error) = keyring::v1::Entry::store_status() {
        tracing::warn!("no keyring: {error}");
    }
}

/// Stores the password of `destination`, then reads it back.
pub fn store(destination: &str, password: &Password) -> Result<(), Failure> {
    let (user, secret) = (destination.to_string(), password.clone());
    let cancel = Cancel::default();
    patiently(&cancel, move || {
        Entry::new(NAME, &user)?.set_password(secret.reveal())
    })?;

    if load(destination, &cancel)? == *password {
        Ok(())
    } else {
        Err(Failure::KeyringUnavailable)
    }
}

/// The password of `destination`. A keyring that waits for the user is given
/// up as soon as `cancel` is stopped.
pub fn load(destination: &str, cancel: &Cancel) -> Result<Password, Failure> {
    let user = destination.to_string();
    let text = patiently(cancel, move || Entry::new(NAME, &user)?.get_password())?;
    Password::typed(&text).ok_or(Failure::PasswordMissing)
}

/// Forgets the password of a destination the user removed.
pub fn forget(destination: &str) -> Result<(), Failure> {
    let user = destination.to_string();
    let forgotten = patiently(&Cancel::default(), move || {
        Entry::new(NAME, &user)?.delete_credential()
    });
    match forgotten {
        Err(Failure::PasswordMissing) => Ok(()),
        result => result,
    }
}

fn patiently<T: Send + 'static>(
    cancel: &Cancel,
    work: impl FnOnce() -> Result<T, Error> + Send + 'static,
) -> Result<T, Failure> {
    match patience::within(PATIENCE, cancel, work) {
        Some(Ok(value)) => Ok(value),
        Some(Err(Error::NoEntry)) => Err(Failure::PasswordMissing),
        Some(Err(error)) => {
            // Safe to log: the two errors that carry the secret, BadEncoding
            // and BadDataFormat, do not print it.
            tracing::warn!("keyring: {error}");
            Err(match error {
                Error::NoStorageAccess(_) => Failure::KeyringLocked,
                _ => Failure::KeyringUnavailable,
            })
        }
        None if cancel.is_stopped() => Err(Failure::Stopped),
        None => {
            tracing::warn!("keyring: no answer");
            Err(Failure::KeyringLocked)
        }
    }
}

/// Puts a store in memory in the place of the keyring. The same one for all the tests of
/// the process: another one would take away the passwords of those under way.
#[cfg(test)]
pub(crate) fn in_memory() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        keyring_core::set_default_store(keyring_core::mock::Store::new().unwrap());
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_is_stored_read_and_forgotten() {
        in_memory();
        let password = Password::generate().unwrap();
        let load = |id| load(id, &Cancel::default());

        assert_eq!(load("d1"), Err(Failure::PasswordMissing));
        store("d1", &password).unwrap();
        assert_eq!(load("d1"), Ok(password));
        assert_eq!(load("d2"), Err(Failure::PasswordMissing));

        let entry = Entry::new(NAME, "d1").unwrap();
        let mock: &keyring_core::mock::Cred = entry.as_any().downcast_ref().unwrap();
        mock.set_error(Error::NoStorageAccess("locked".into()));
        assert_eq!(load("d1"), Err(Failure::KeyringLocked));

        forget("d1").unwrap();
        forget("d1").unwrap();
        assert_eq!(load("d1"), Err(Failure::PasswordMissing));
    }
}
