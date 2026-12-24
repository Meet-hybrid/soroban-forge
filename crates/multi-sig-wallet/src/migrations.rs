use soroban_forge_shared_utils::ForgeError;
use soroban_sdk::Env;

pub(crate) fn migrate(_env: &Env, from_version: u32) -> Result<(), ForgeError> {
    match from_version {
        1 => Ok(()),
        _ => Err(ForgeError::InvalidInput),
    }
}
