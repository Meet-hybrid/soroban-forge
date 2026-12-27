//! Append-only index of the collections that have royalties configured.
//!
//! Each collection takes one slot, in first-configuration order, so a page
//! costs at most `limit` slot reads however large the index grows.

use soroban_forge_shared_utils::ForgeError;
use soroban_sdk::{Address, Env, Vec};

use crate::{bump_entry, CollectionPage, DataKey, MAX_COLLECTION_PAGE_SIZE};

/// Add `collection` to the index unless it is already listed.
pub(crate) fn register(env: &Env, collection: &Address) -> Result<(), ForgeError> {
    let position_key = DataKey::CollectionPosition(collection.clone());
    if env.storage().persistent().has(&position_key) {
        bump(env, collection);
        return Ok(());
    }
    let position = count(env);
    let next = position
        .checked_add(1)
        .ok_or(ForgeError::ArithmeticOverflow)?;
    let storage = env.storage().persistent();
    storage.set(&DataKey::CollectionAt(position), collection);
    storage.set(&position_key, &position);
    storage.set(&DataKey::CollectionCount, &next);
    bump(env, collection);
    Ok(())
}

/// Extend the TTL of the entries that keep `collection` listed. Does nothing
/// for a collection that is not in the index.
pub(crate) fn bump(env: &Env, collection: &Address) {
    let position_key = DataKey::CollectionPosition(collection.clone());
    let Some(position) = env.storage().persistent().get::<_, u32>(&position_key) else {
        return;
    };
    bump_entry(env, &position_key);
    bump_entry(env, &DataKey::CollectionAt(position));
    bump_entry(env, &DataKey::CollectionCount);
}

/// Read up to `limit` collections starting at slot `cursor`.
pub(crate) fn page(env: &Env, cursor: u32, limit: u32) -> Result<CollectionPage, ForgeError> {
    if limit == 0 || limit > MAX_COLLECTION_PAGE_SIZE {
        return Err(ForgeError::InvalidInput);
    }
    let total = count(env);
    let end = cursor.saturating_add(limit).min(total);
    let mut collections = Vec::new(env);
    for position in cursor..end {
        let collection = env
            .storage()
            .persistent()
            .get(&DataKey::CollectionAt(position))
            .ok_or(ForgeError::NotFound)?;
        collections.push_back(collection);
    }
    Ok(CollectionPage {
        collections,
        next_cursor: (end < total).then_some(end),
    })
}

fn count(env: &Env) -> u32 {
    env.storage()
        .persistent()
        .get(&DataKey::CollectionCount)
        .unwrap_or(0)
}
