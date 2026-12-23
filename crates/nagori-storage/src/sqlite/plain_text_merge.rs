//! Migration that gives every plain-text entry the dedupe hash a capture of the
//! same text has.
//!
//! Earlier builds keyed an entry that was added, edited or kept as a secret on
//! its body hash, and a captured one on the hash of its representation set, so
//! the same text could be listed twice. The entries still on the body hash move
//! to the other one, and where a captured entry already holds it the two become
//! one.

use std::str::FromStr;

use nagori_core::{
    AppError, ContentHash, EntryId, EntryLabel, Result, factory::plain_text_set_hash,
};
use rusqlite::{OptionalExtension, Transaction, params};

use super::convert::{json_err, parse_sensitivity_strict, sensitivity_rank, storage_err};
use super::entry::purge_derived_data_withheld_at;
use super::label::write_label;
use super::search::delete_search_rows;

pub(super) fn unify_plain_text(tx: &Transaction<'_>) -> Result<()> {
    let mut waiting = entries_on_body_hash(tx)?;
    // Text that spells out what another text's hash is computed from has that
    // hash as its body hash, so the other entry can only move once this one
    // has. Such entries wait for the next round, until none of them can move.
    loop {
        let before = waiting.len();
        let mut blocked = Vec::new();
        for (id, set_hash) in waiting {
            if !move_to(tx, &id, &set_hash)? {
                blocked.push((id, set_hash));
            }
        }
        if blocked.is_empty() || blocked.len() == before {
            return Ok(());
        }
        waiting = blocked;
    }
}

/// Give the entry `id` its new hash, folding it together with the entry that
/// already has it. Returns `false`, changing nothing, while an entry with
/// another text holds the hash.
fn move_to(tx: &Transaction<'_>, id: &str, set_hash: &str) -> Result<bool> {
    // The hash is unique among live entries, so there is at most one.
    let twin = tx
        .query_row(
            "SELECT e.id,
                    (SELECT text_content FROM entry_representations
                     WHERE entry_id = e.id AND role = 'primary')
                    IS (SELECT text_content FROM entry_representations
                        WHERE entry_id = ?2 AND role = 'primary')
             FROM entries e
             WHERE e.representation_set_hash = ?1 AND e.deleted_at IS NULL",
            params![set_hash, id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?)),
        )
        .optional()
        .map_err(storage_err)?;
    let kept = match twin {
        Some((twin, true)) => merge(tx, id, &twin)?,
        Some((_, false)) => return Ok(false),
        None => id.to_owned(),
    };
    tx.execute(
        "UPDATE entries SET representation_set_hash = ?1 WHERE id = ?2",
        params![set_hash, kept],
    )
    .map_err(storage_err)?;
    Ok(true)
}

/// Live entries whose only representation is plain text and whose dedupe hash
/// is still the body hash, with the hash they should have.
///
/// A row whose body hash does not match its stored text is left alone: nothing
/// then guarantees that it is the only one with that text.
fn entries_on_body_hash(tx: &Transaction<'_>) -> Result<Vec<(String, String)>> {
    let mut stmt = tx
        .prepare(
            "SELECT e.id, e.content_hash, r.text_content
             FROM entries e
             JOIN entry_representations r ON r.entry_id = e.id
             WHERE e.deleted_at IS NULL
               AND e.representation_set_hash = e.content_hash
               AND e.content_kind IN ('text', 'url', 'code')
               AND r.role = 'primary' AND r.ordinal = 0
               AND r.mime_type = 'text/plain' AND r.text_content IS NOT NULL
               AND (SELECT COUNT(*) FROM entry_representations o
                    WHERE o.entry_id = e.id) = 1",
        )
        .map_err(storage_err)?;
    let mut rows = stmt.query([]).map_err(storage_err)?;
    let mut found = Vec::new();
    // One body in memory at a time; only the hashes are collected.
    while let Some(row) = rows.next().map_err(storage_err)? {
        let content_hash: String = row.get(1).map_err(storage_err)?;
        let text = row
            .get_ref(2)
            .map_err(storage_err)?
            .as_str()
            .map_err(|err| AppError::storage(err.to_string()))?;
        if ContentHash::sha256(text.as_bytes()).value == content_hash {
            let id = row.get(0).map_err(storage_err)?;
            found.push((id, plain_text_set_hash(text).value));
        }
    }
    Ok(found)
}

/// Fold two entries with the same text into one and return its id.
///
/// The pinned one stays, then the named one, then the newer. It ends up as if
/// the text had been copied into it: the latest times and source, the stricter
/// sensitivity, and every use of either.
fn merge(tx: &Transaction<'_>, a: &str, b: &str) -> Result<String> {
    let kept: String = tx
        .query_row(
            "SELECT e.id FROM entries e
             LEFT JOIN entry_labels l ON l.entry_id = e.id
             WHERE e.id IN (?1, ?2)
             ORDER BY e.pinned DESC, l.entry_id IS NOT NULL DESC, e.created_at DESC, e.id
             LIMIT 1",
            params![a, b],
            |row| row.get(0),
        )
        .map_err(storage_err)?;
    let gone = if kept == a { b } else { a };

    if let Some(label) = merged_label(tx, &kept, gone)? {
        write_label(tx, entry_id(&kept)?, &label)?;
    }

    let sensitivity_of = |id: &str| {
        tx.query_row(
            "SELECT sensitivity FROM entries WHERE id = ?1",
            params![id],
            |row| parse_sensitivity_strict(&row.get::<_, String>(0)?),
        )
        .map_err(storage_err)
    };
    let theirs = sensitivity_of(gone)?;
    if sensitivity_rank(theirs) > sensitivity_rank(sensitivity_of(&kept)?) {
        // The stricter entry's search text is the one that was redacted for it.
        delete_search_rows(tx, &kept)?;
        for table in ["search_documents", "ngrams"] {
            tx.execute(
                &format!("UPDATE {table} SET entry_id = ?1 WHERE entry_id = ?2"),
                params![kept, gone],
            )
            .map_err(storage_err)?;
        }
        purge_derived_data_withheld_at(tx, &kept, theirs)?;
        tx.execute(
            "UPDATE entries SET sensitivity = (SELECT sensitivity FROM entries WHERE id = ?2)
             WHERE id = ?1",
            params![kept, gone],
        )
        .map_err(storage_err)?;
    }

    // Every right-hand side reads the row as it was before the update.
    tx.execute(
        "UPDATE entries AS k SET
            source_app_name = iif(g.wins, g.source_app_name, k.source_app_name),
            source_bundle_id = iif(g.wins, g.source_bundle_id, k.source_bundle_id),
            source_executable_path = iif(g.wins, g.source_executable_path, k.source_executable_path),
            created_at = max(k.created_at, g.created_at),
            updated_at = max(k.updated_at, g.updated_at),
            last_used_at = coalesce(max(k.last_used_at, g.last_used_at), k.last_used_at, g.last_used_at),
            use_count = k.use_count + g.use_count,
            archived = min(k.archived, g.archived),
            expires_at = max(k.expires_at, g.expires_at)
         FROM (
            -- The newer source wins, but a known one over none (CLI `add`).
            SELECT o.*,
                   coalesce(o.source_app_name, o.source_bundle_id, o.source_executable_path)
                       IS NOT NULL
                   AND (o.created_at > s.created_at
                        OR coalesce(s.source_app_name, s.source_bundle_id, s.source_executable_path)
                           IS NULL) AS wins
            FROM entries o JOIN entries s ON s.id = ?1
            WHERE o.id = ?2
         ) AS g
         WHERE k.id = ?1",
        params![kept, gone],
    )
    .map_err(storage_err)?;
    delete_search_rows(tx, gone)?;
    tx.execute("DELETE FROM entries WHERE id = ?1", params![gone])
        .map_err(storage_err)?;
    Ok(kept)
}

/// The kept entry's label with the other's name and aliases as further aliases,
/// so both are still found by every word the user gave them. `None` leaves the
/// kept entry's label as it is.
fn merged_label(tx: &Transaction<'_>, kept: &str, gone: &str) -> Result<Option<EntryLabel>> {
    let label_of = |id: &str| -> Result<Option<EntryLabel>> {
        tx.query_row(
            "SELECT name, aliases_json FROM entry_labels WHERE entry_id = ?1",
            params![id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()
        .map_err(storage_err)?
        .map(|(name, aliases)| {
            Ok(EntryLabel {
                name,
                aliases: serde_json::from_str(&aliases).map_err(json_err)?,
            })
        })
        .transpose()
    };
    let Some(theirs) = label_of(gone)? else {
        return Ok(None);
    };
    let Some(ours) = label_of(kept)? else {
        return Ok(Some(theirs));
    };
    let mut aliases = ours.aliases;
    aliases.push(theirs.name);
    aliases.extend(theirs.aliases);
    EntryLabel::new(&ours.name, &aliases).map(Some)
}

fn entry_id(id: &str) -> Result<EntryId> {
    EntryId::from_str(id).map_err(|err| AppError::storage(err.to_string()))
}
