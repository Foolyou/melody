use anyhow::{Result, ensure};
use melody_security::{lock, random, unlock};
use melody_transport::b64;
use security_framework::{
    access_control::{ProtectionMode, SecAccessControl},
    passwords::{PasswordOptions, get_generic_password, set_generic_password_options},
};
use zeroize::Zeroizing;

const SERVICE: &str = "Melody.Client.Identity.v1";
const DOMAIN: &[u8] = b"melody/ios/device-identity/v1";
const ID_SIZE: usize = 16;
const SEED_SIZE: usize = 32;

pub(super) fn protect(data: &[u8], writing: bool) -> Result<Zeroizing<Vec<u8>>> {
    if writing {
        ensure!(data.len() == SEED_SIZE, "invalid device identity");
        let account = random::<ID_SIZE>();
        let key = Zeroizing::new(random::<32>());
        let mut options = PasswordOptions::new_generic_password(SERVICE, &b64(account));
        options.set_access_control(SecAccessControl::create_with_protection(
            Some(ProtectionMode::AccessibleWhenUnlockedThisDeviceOnly),
            0,
        )?);
        let mut sealed = Zeroizing::new(account.to_vec());
        sealed.extend(lock(&key, DOMAIN, data)?);
        set_generic_password_options(&key[..], options)?;
        Ok(sealed)
    } else {
        ensure!(
            data.len() == ID_SIZE + 40 + SEED_SIZE,
            "invalid sealed identity"
        );
        let (account, sealed) = data.split_at(ID_SIZE);
        let key = Zeroizing::new(get_generic_password(SERVICE, &b64(account))?);
        unlock(key.as_slice().try_into()?, DOMAIN, sealed)
    }
}
