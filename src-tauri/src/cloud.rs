//! Originals kept only in the cloud (iCloud Photos with "Optimize Storage"). Reading one
//! downloads all of it, which costs data and the space the phone had freed. So nothing
//! downloads unless the work running on this thread said it may ([`allow`]): the viewer for
//! the item it shows, and copies and edits the user asked for. Everything else (backfills,
//! look-ahead, duplicate search) gets `DriverError::Away` and does without.

use std::cell::Cell;

thread_local! {
    static ALLOWED: Cell<Option<Option<i64>>> = const { Cell::new(None) };
}

/// Downloads are allowed on this thread while this lives.
pub struct Allow(Option<Option<i64>>);

impl Drop for Allow {
    fn drop(&mut self) {
        ALLOWED.set(self.0);
    }
}

/// Allows downloads on this thread; `media`: the item the viewer waits for, if it does.
#[must_use]
pub fn allow(media: Option<i64>) -> Allow {
    Allow(ALLOWED.replace(Some(media)))
}

/// `None`: no downloads here. Otherwise the item the viewer waits for, if any.
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
pub fn allowed() -> Option<Option<i64>> {
    ALLOWED.get()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_inside_the_scope() {
        assert_eq!(allowed(), None);
        {
            let _copy = allow(None);
            assert_eq!(allowed(), Some(None));
            {
                let _shown = allow(Some(7));
                assert_eq!(allowed(), Some(Some(7)));
            }
            assert_eq!(allowed(), Some(None));
            assert_eq!(std::thread::spawn(allowed).join().unwrap(), None, "other threads decide for themselves");
        }
        assert_eq!(allowed(), None);
    }
}
