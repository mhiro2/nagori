//! The rest of a search, past the page the palette shows first.
//!
//! The first page stays the plain search it always was. When the user asks for
//! more, the whole order is worked out once and kept here as ids, and every
//! further page reads its rows from that fixed order. Rows are therefore never
//! repeated or skipped between pages, and always show the entry as it is now:
//! no body, preview or name is kept, only which entries come next and why.

use std::collections::HashSet;
use std::sync::{Mutex, MutexGuard, PoisonError};

use nagori_core::{EntryId, RankedEntry, Ranking, SearchQuery, SearchResult};

/// Where the next page of a search starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchCursor {
    pub session: u64,
    pub offset: usize,
}

/// One further page of a search.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchPage {
    pub results: Vec<SearchResult>,
    /// Where the page after this one starts; `None` once every ordered entry
    /// was handed out.
    pub next: Option<SearchCursor>,
    /// More entries match than the search could order, so reaching the end is
    /// not the end of the matches.
    pub truncated: bool,
}

#[derive(Debug)]
struct Session {
    id: u64,
    query: SearchQuery,
    entries: Vec<RankedEntry>,
    truncated: bool,
}

/// The one search being paged through.
///
/// Only the newest is kept: there is one palette, and a query or filter change
/// makes the previous order useless.
#[derive(Debug, Default)]
pub(crate) struct SearchSessions {
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    last_id: u64,
    current: Option<Session>,
}

/// What [`SearchSessions::slice`] hands out for a stretch of the order.
pub(crate) struct Slice {
    pub(crate) query: SearchQuery,
    pub(crate) entries: Vec<RankedEntry>,
    /// Entries in the whole order, to tell whether more follow.
    pub(crate) total: usize,
    pub(crate) truncated: bool,
}

impl SearchSessions {
    fn state(&self) -> MutexGuard<'_, State> {
        // Plain data with no invariant a panic could break half-way.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Claim the id of a session about to be ordered. The previous session is
    /// dropped now, so two orders are never held at once.
    pub(crate) fn begin(&self) -> u64 {
        let mut state = self.state();
        state.current = None;
        state.last_id += 1;
        state.last_id
    }

    /// Keep the order worked out for `id`, without the entries already
    /// `listed`. Ignored when a newer session began (or [`Self::close`] ran)
    /// while it was being worked out.
    pub(crate) fn store(&self, id: u64, query: SearchQuery, ranking: Ranking, listed: &[EntryId]) {
        let listed: HashSet<&EntryId> = listed.iter().collect();
        let mut entries = ranking.entries;
        entries.retain(|entry| !listed.contains(&entry.entry_id));
        entries.shrink_to_fit();
        let mut state = self.state();
        if state.last_id != id {
            return;
        }
        state.current = Some(Session {
            id,
            query,
            entries,
            truncated: ranking.truncated,
        });
    }

    /// Up to `count` entries from `cursor` on, or `None` when that session is
    /// no longer the current one.
    pub(crate) fn slice(&self, cursor: SearchCursor, count: usize) -> Option<Slice> {
        let state = self.state();
        let session = state
            .current
            .as_ref()
            .filter(|session| session.id == cursor.session)?;
        let total = session.entries.len();
        let start = cursor.offset.min(total);
        let end = start.saturating_add(count).min(total);
        Some(Slice {
            query: session.query.clone(),
            entries: session.entries[start..end].to_vec(),
            total,
            truncated: session.truncated,
        })
    }

    /// Forget the current session, and any still being worked out.
    pub(crate) fn close(&self) {
        let mut state = self.state();
        state.current = None;
        state.last_id += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ranking(ids: &[EntryId]) -> Ranking {
        Ranking {
            entries: ids.iter().copied().map(RankedEntry::unscored).collect(),
            truncated: false,
        }
    }

    fn query() -> SearchQuery {
        SearchQuery::new("", "", 50)
    }

    fn ids(count: usize) -> Vec<EntryId> {
        (0..count).map(|_| EntryId::new()).collect()
    }

    #[test]
    fn hands_out_what_is_not_listed_yet_in_order() {
        let sessions = SearchSessions::default();
        let all = ids(5);
        let id = sessions.begin();
        sessions.store(id, query(), ranking(&all), &[all[0], all[2]]);

        let slice = sessions
            .slice(
                SearchCursor {
                    session: id,
                    offset: 1,
                },
                10,
            )
            .expect("current session");
        let got: Vec<_> = slice.entries.iter().map(|entry| entry.entry_id).collect();
        assert_eq!(got, vec![all[3], all[4]]);
        assert_eq!(slice.total, 3);
    }

    #[test]
    fn a_newer_session_or_a_close_retires_the_older_one() {
        let sessions = SearchSessions::default();
        let first = sessions.begin();
        sessions.store(first, query(), ranking(&ids(2)), &[]);
        let second = sessions.begin();
        let at = |session| SearchCursor { session, offset: 0 };
        assert!(sessions.slice(at(first), 1).is_none());

        // The older order arriving late must not replace the newer session.
        sessions.store(second, query(), ranking(&ids(2)), &[]);
        sessions.store(first, query(), ranking(&ids(1)), &[]);
        assert_eq!(sessions.slice(at(second), 1).expect("current").total, 2);

        // Nor may one finish into a palette that closed meanwhile.
        let third = sessions.begin();
        sessions.close();
        sessions.store(third, query(), ranking(&ids(2)), &[]);
        assert!(sessions.slice(at(third), 1).is_none());
    }
}
