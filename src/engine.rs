use crate::model::{Operation, Output, Snapshot, Source, SourceKind};
use anyhow::{Context, Result, ensure};

pub trait Backend {
    fn current(&mut self) -> Result<String>;
    fn list(&mut self) -> Result<Vec<Source>>;
    /// Most recent direct layout reported by the OS, if available.
    fn preferred_layout(&mut self) -> Result<Option<String>> {
        Ok(None)
    }
    /// Recheck before a delayed native request, including any fallback.
    fn select(&mut self, id: &str, check: &dyn Fn() -> Result<()>) -> Result<()>;
}

fn require_enabled(sources: &[Source], id: &str) -> Result<()> {
    ensure!(
        !id.is_empty() && id.len() <= 512 && !id.contains(char::is_control),
        "invalid input source ID"
    );
    ensure!(
        sources.iter().any(|s| s.id == id),
        "input source {id:?} is not enabled, use 'list' to see available sources"
    );
    Ok(())
}

fn command_layout(backend: &mut dyn Backend, sources: &[Source], current: &str) -> Result<String> {
    let layouts = sources.iter().filter(|s| s.kind == SourceKind::AsciiLayout);
    if layouts.clone().any(|s| s.id == current) {
        return Ok(current.to_owned());
    }
    let preferred = backend.preferred_layout()?;
    // min_by_key keeps the first enabled layout when the OS has no usable preference.
    layouts
        .min_by_key(|s| Some(&s.id) != preferred.as_ref())
        .map(|s| s.id.clone())
        .context("no ASCII keyboard layout enabled")
}

pub struct Plan {
    target: Option<String>,
    output: Output,
}

impl Plan {
    pub fn apply(
        self,
        backend: &mut dyn Backend,
        check: impl Fn() -> Result<()>,
    ) -> Result<Output> {
        check()?;
        if let Some(id) = self.target {
            backend.select(&id, &check)?;
        }
        Ok(self.output)
    }
}

/// Resolve the keyboard action and next snapshot separately. The host can
/// stage the write now and publish it only after selection succeeds.
pub fn plan(
    backend: &mut dyn Backend,
    pending: Option<&Snapshot>,
    op: Operation,
) -> Result<(Plan, Option<Snapshot>)> {
    use Operation::*;
    let mut next = pending.cloned();
    let mut plan = Plan {
        target: None,
        output: Output::Done,
    };
    match op {
        Get {} => plan.output = Output::Id(backend.current()?),
        List {} => plan.output = Output::Sources(backend.list()?),
        Status {} => {
            plan.output = Output::Status {
                current: backend.current()?,
                snapshot: pending.cloned(),
            };
        }
        Set { id } => {
            require_enabled(&backend.list()?, &id)?;
            plan.target = Some(id);
        }
        Toggle { a, b } => {
            let sources = backend.list()?;
            require_enabled(&sources, &a)?;
            require_enabled(&sources, &b)?;
            ensure!(a != b, "toggle requires two different sources");
            plan.target = Some(if backend.current()? == a { b } else { a });
        }
        Save {} => {
            let saved = backend.current()?;
            require_enabled(&backend.list()?, &saved)?;
            next = Some(Snapshot {
                saved,
                forced: None,
            });
        }
        Forget {} => next = None,
        Ascii {} | Normal { .. } | Finish { .. } => {
            let current = backend.current()?;
            let sources = backend.list()?;
            let target = match &op {
                Normal { id: Some(id) } | Finish { id: Some(id) } => {
                    require_enabled(&sources, id)?;
                    id.clone()
                }
                _ => command_layout(backend, &sources, &current)?,
            };
            let switching = current != target;
            match op {
                Normal { .. } if switching => {
                    let saved = next
                        .filter(|s| s.forced.as_ref() == Some(&current))
                        .map_or(current, |s| s.saved);
                    require_enabled(&sources, &saved)?;
                    next = Some(Snapshot {
                        saved,
                        forced: Some(target.clone()),
                    });
                }
                // A manual choice supersedes an earlier automatic switch.
                Normal { .. } => next = next.filter(|s| !s.overridden(&current)),
                Finish { .. } => next = next.filter(|s| s.forced.is_none()),
                _ => {}
            }
            plan.target = switching.then_some(target);
        }
        Insert {} | Restore {} => {
            let manual = matches!(op, Restore {});
            if let Some(snapshot) = next.take_if(|s| manual || s.forced.is_some()) {
                let current = backend.current()?;
                if (manual || !snapshot.overridden(&current)) && current != snapshot.saved {
                    require_enabled(&backend.list()?, &snapshot.saved)?;
                    plan.target = Some(snapshot.saved);
                }
            } else {
                ensure!(!manual, "no saved input source in this scope");
            }
        }
    }
    Ok((plan, next))
}

impl Snapshot {
    fn overridden(&self, current: &str) -> bool {
        self.forced.as_deref().is_some_and(|id| id != current)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Operation::*;

    fn run(
        backend: &mut dyn Backend,
        state: &mut Option<Snapshot>,
        op: Operation,
    ) -> Result<Output> {
        let (action, next) = plan(backend, state.as_ref(), op)?;
        let out = action.apply(backend, || Ok(()))?;
        *state = next;
        Ok(out)
    }

    const PREFERRED: &str = "preferred";
    const ALTERNATIVE: &str = "alternative";
    struct Fake {
        id: String,
        failed: bool,
        switches: usize,
        preferred: Option<&'static str>,
        layouts: bool,
    }
    impl Fake {
        fn new() -> Self {
            Self {
                id: "zh".into(),
                failed: false,
                switches: 0,
                preferred: Some(PREFERRED),
                layouts: true,
            }
        }
    }
    impl Backend for Fake {
        fn current(&mut self) -> Result<String> {
            Ok(self.id.clone())
        }
        fn list(&mut self) -> Result<Vec<Source>> {
            use SourceKind::*;
            Ok([
                ("zh", InputMethod),
                ("ja", InputMethod),
                ("ko", InputMethod),
                ("vi", InputMethod),
                ("transliteration", InputMethod),
                ("unclassified", Unknown),
                ("non-latin", NonAsciiLayout),
                ("custom", AsciiLayout),
                (ALTERNATIVE, AsciiLayout),
                (PREFERRED, AsciiLayout),
            ]
            .into_iter()
            .filter(|(_, kind)| self.layouts || *kind != AsciiLayout)
            .map(|(id, kind)| Source {
                id: id.into(),
                name: id.into(),
                kind,
                languages: vec![],
            })
            .collect())
        }
        fn preferred_layout(&mut self) -> Result<Option<String>> {
            Ok(self.preferred.map(str::to_owned))
        }
        fn select(&mut self, id: &str, _: &dyn Fn() -> Result<()>) -> Result<()> {
            self.switches += 1;
            ensure!(!self.failed, "unavailable");
            self.id = id.into();
            Ok(())
        }
    }

    #[test]
    fn finish_checks_the_actual_layout_and_discards_only_automatic_restores() -> Result<()> {
        let (mut b, mut s) = (Fake::new(), None);
        run(&mut b, &mut s, Normal { id: None })?;
        b.id = "ja".into();
        b.failed = true;
        assert!(run(&mut b, &mut s, Finish { id: None }).is_err());
        assert_eq!(s.as_ref().unwrap().saved, "zh");
        b.failed = false;
        run(&mut b, &mut s, Finish { id: None })?;
        assert_eq!(b.id, PREFERRED);
        assert!(s.is_none());
        let count = b.switches;
        run(&mut b, &mut s, Finish { id: None })?;
        assert_eq!(b.switches, count);
        run(&mut b, &mut s, Save {})?;
        run(
            &mut b,
            &mut s,
            Finish {
                id: Some(ALTERNATIVE.into()),
            },
        )?;
        assert_eq!(b.id, ALTERNATIVE);
        run(&mut b, &mut s, Restore {})?;
        assert_eq!(b.id, PREFERRED);
        Ok(())
    }

    #[test]
    fn normal_never_leaves_an_unrestorable_source() -> Result<()> {
        let (mut b, mut s) = (Fake::new(), None);
        run(&mut b, &mut s, Save {})?;
        let saved = s.clone();
        b.id = "no-longer-enabled".into();
        for id in [None, Some(ALTERNATIVE.into())] {
            assert!(run(&mut b, &mut s, Normal { id }).is_err());
            assert_eq!(s, saved);
            assert_eq!(b.switches, 0);
        }
        Ok(())
    }

    #[test]
    fn insert_never_consumes_a_manual_save() -> Result<()> {
        let (mut b, mut s) = (Fake::new(), None);
        run(&mut b, &mut s, Save {})?;
        b.id = "custom".into();
        run(&mut b, &mut s, Normal { id: None })?;
        run(&mut b, &mut s, Insert {})?;
        assert_eq!(b.id, "custom");
        assert_eq!(b.switches, 0);
        run(&mut b, &mut s, Restore {})?;
        assert_eq!(b.id, "zh");
        assert!(s.is_none());
        Ok(())
    }

    #[test]
    fn direct_layout_is_not_replaced_or_saved() -> Result<()> {
        let (mut b, mut s) = (Fake::new(), None);
        b.id = "custom".into();
        for op in [Normal { id: None }, Ascii {}, Insert {}] {
            run(&mut b, &mut s, op)?;
            assert_eq!(b.id, "custom");
            assert_eq!(s, None);
        }
        assert_eq!(b.switches, 0);
        Ok(())
    }

    #[test]
    fn duplicate_events_preserve_the_first_snapshot() -> Result<()> {
        let (mut b, mut s) = (Fake::new(), None);
        for op in [
            Normal { id: None },
            Normal { id: None },
            Normal {
                id: Some(ALTERNATIVE.into()),
            },
            Insert {},
            Insert {},
        ] {
            run(&mut b, &mut s, op)?;
        }
        assert_eq!(b.id, "zh");
        assert_eq!(b.switches, 3);
        assert_eq!(s, None);
        Ok(())
    }

    #[test]
    fn manual_override_survives_insert_but_not_explicit_restore() -> Result<()> {
        let (mut b, mut s) = (Fake::new(), None);
        for op in [
            Normal { id: None },
            Set {
                id: ALTERNATIVE.into(),
            },
            Insert {},
        ] {
            run(&mut b, &mut s, op)?;
        }
        assert_eq!(b.id, ALTERNATIVE);
        assert_eq!(s, None);
        for op in [
            Normal {
                id: Some(PREFERRED.into()),
            },
            Set { id: "zh".into() },
            Restore {},
        ] {
            run(&mut b, &mut s, op)?;
        }
        assert_eq!(b.id, ALTERNATIVE);
        assert!(run(&mut b, &mut s, Restore {}).is_err());
        Ok(())
    }

    #[test]
    fn failed_switch_does_not_consume_or_replace_saved_source() -> Result<()> {
        let (mut b, mut s) = (Fake::new(), None);
        b.failed = true;
        assert!(run(&mut b, &mut s, Normal { id: None }).is_err());
        assert_eq!(s, None);
        b.failed = false;
        run(&mut b, &mut s, Normal { id: None })?;
        b.failed = true;
        assert!(run(&mut b, &mut s, Insert {}).is_err());
        assert_eq!(s.as_ref().unwrap().saved, "zh");
        b.failed = false;
        run(&mut b, &mut s, Insert {})?;
        assert_eq!(b.id, "zh");
        Ok(())
    }

    #[test]
    fn independent_scopes_and_explicit_save() -> Result<()> {
        let (mut b, mut a, mut c) = (Fake::new(), None, None);
        run(&mut b, &mut a, Save {})?;
        run(&mut b, &mut c, Ascii {})?;
        run(&mut b, &mut c, Save {})?;
        run(&mut b, &mut a, Restore {})?;
        assert_eq!(b.id, "zh");
        run(&mut b, &mut c, Restore {})?;
        assert_eq!(b.id, PREFERRED);
        Ok(())
    }

    #[test]
    fn command_mode_restores_exact_source_without_language_matching() -> Result<()> {
        for id in [
            "zh",
            "ja",
            "ko",
            "vi",
            "transliteration",
            "unclassified",
            "non-latin",
        ] {
            let (mut b, mut s) = (Fake::new(), None);
            b.id = id.into();
            run(&mut b, &mut s, Normal { id: None })?;
            assert_eq!(b.id, PREFERRED);
            assert_eq!(s.as_ref().unwrap().saved, id);
            run(&mut b, &mut s, Insert {})?;
            assert_eq!(b.id, id);
            assert_eq!(s, None);
        }
        Ok(())
    }

    #[test]
    fn only_enabled_direct_layouts_are_automatic_targets() -> Result<()> {
        for preferred in [
            None,
            Some("missing"),
            Some("vi"),
            Some("non-latin"),
            Some("unclassified"),
        ] {
            let (mut b, mut s) = (Fake::new(), None);
            b.preferred = preferred;
            run(&mut b, &mut s, Ascii {})?;
            assert_eq!(b.id, "custom");
            assert_eq!(s, None);
        }
        let (mut b, mut s) = (Fake::new(), None);
        b.layouts = false;
        run(&mut b, &mut s, Save {})?;
        for op in [Ascii {}, Normal { id: None }] {
            assert!(run(&mut b, &mut s, op).is_err());
            assert_eq!(s.as_ref().unwrap().saved, "zh");
            assert_eq!(b.switches, 0);
        }
        // An explicit target is the user's decision, even for an input mode.
        run(
            &mut b,
            &mut s,
            Normal {
                id: Some("ko".into()),
            },
        )?;
        assert_eq!(b.id, "ko");
        run(&mut b, &mut s, Insert {})?;
        assert_eq!(b.id, "zh");
        Ok(())
    }

    #[test]
    fn manual_layout_change_cancels_pending_automatic_restore() -> Result<()> {
        let (mut b, mut s) = (Fake::new(), None);
        run(&mut b, &mut s, Normal { id: None })?;
        b.id = "custom".into();
        run(&mut b, &mut s, Normal { id: None })?;
        assert!(s.is_none());
        assert_eq!(b.id, "custom");
        Ok(())
    }

    #[test]
    fn validate_all_targets_before_switching() -> Result<()> {
        let (mut b, mut s) = (Fake::new(), None);
        for op in [
            Set {
                id: "missing".into(),
            },
            Toggle {
                a: PREFERRED.into(),
                b: "missing".into(),
            },
            Normal {
                id: Some("missing".into()),
            },
        ] {
            assert!(run(&mut b, &mut s, op).is_err());
        }
        assert_eq!(b.switches, 0);
        for id in [PREFERRED, ALTERNATIVE] {
            run(
                &mut b,
                &mut s,
                Toggle {
                    a: PREFERRED.into(),
                    b: ALTERNATIVE.into(),
                },
            )?;
            assert_eq!(b.id, id);
        }
        Ok(())
    }
}
