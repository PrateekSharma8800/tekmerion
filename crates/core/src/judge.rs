//! What happens to each line when a source is crossed out. Plain code, no AI.

use serde::{Deserialize, Serialize};

use crate::{Claim, Line, Notice, Report, Source, Verdict};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// At least one independent source is left, and its quote was checked. It
    /// does not mean the line is true.
    Stands,
    /// A source is left, but nobody has confirmed that it backs the line.
    NotChecked,
    Falls,
    /// Something under it changed, so the user should look at it.
    CheckAgain,
    /// Nothing was ever cited for it.
    NoSource,
    /// The user took the line out.
    Dropped,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// Its sources are crossed out. Any that is not says something else.
    SourcesGone,
    /// None of its sources say this.
    NotSupported,
    /// All that is left has been retracted.
    LeftRetracted,
    /// All that is left repeats or counts a source that is gone, or is retracted.
    LeftNotIndependent,
    /// What is left was never reviewed, was unclear, or could not be opened.
    LeftNotChecked,
    /// It rests on a line that is not checked.
    LineNotChecked,
    /// It rests on lines that fell, were dropped, need a check or cite nothing.
    LineChanged,
}

/// Where one line stands now. Worked out each time, never saved.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Standing {
    pub line: String,
    pub state: State,
    pub reason: Option<Reason>,
    /// Its sources that still back it, even weakly.
    pub left: Vec<String>,
    /// Its sources that are crossed out.
    pub gone: Vec<String>,
    /// The lines it rests on that do not stand.
    pub because: Vec<String>,
    /// The saved suggestion can be offered: the line needs one, and every
    /// claim in it still holds.
    pub offer_suggestion: bool,
}

/// What one source holds up: the lines that would change without it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Leaning {
    pub source: String,
    /// Lines that would fall.
    pub falls: Vec<String>,
    /// Lines that would no longer stand, but would not fall either.
    pub check: Vec<String>,
}

/// How many lines there are of each kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Counts {
    pub stands: usize,
    pub not_checked: usize,
    pub falls: usize,
    pub check_again: usize,
    pub no_source: usize,
    pub dropped: usize,
}

#[derive(PartialEq)]
enum Backing {
    None,
    Retracted,
    NotIndependent,
    NotChecked,
    Good,
}

impl Report {
    /// One answer per line, in the same order.
    pub fn judge(&self) -> Vec<Standing> {
        let mut done: Vec<Standing> = Vec::with_capacity(self.lines.len());
        for line in &self.lines {
            // A line rests only on earlier ones, so theirs are ready.
            let standing = self.judge_line(line, &done);
            done.push(standing);
        }
        done
    }

    pub fn counts(&self) -> Counts {
        let mut all = Counts::default();
        for line in self.judge() {
            *match line.state {
                State::Stands => &mut all.stands,
                State::NotChecked => &mut all.not_checked,
                State::Falls => &mut all.falls,
                State::CheckAgain => &mut all.check_again,
                State::NoSource => &mut all.no_source,
                State::Dropped => &mut all.dropped,
            } += 1;
        }
        all
    }

    /// Lines the user should look at first: those that no longer stand, those that
    /// cite nothing, and those with a paper that was retracted or is in doubt,
    /// even if another one still backs them. A paper that the user crossed out
    /// was looked at already. Lines that only nobody checked are not in here.
    pub fn need_attention(&self) -> usize {
        let doubtful = |claim: &String| {
            self.claim(claim)
                .is_some_and(|c| self.has_unseen_retraction(&c.source_id))
        };
        let first = |(line, now): &(&Line, Standing)| match now.state {
            State::Falls | State::CheckAgain | State::NoSource => true,
            State::Stands | State::NotChecked => line.claims.iter().any(doubtful),
            State::Dropped => false,
        };
        self.lines.iter().zip(self.judge()).filter(first).count()
    }

    /// What the report leans on, the heaviest source first. Sources that change
    /// as many lines are level, and stay in the report's own order.
    ///
    /// Each source is compared with itself in good health, so one that is
    /// crossed out or retracted already still shows what rests on it. The
    /// report itself doesn't change.
    pub fn leaning(&self) -> Vec<Leaning> {
        let mut trial = self.clone();
        let mut all: Vec<Leaning> = Vec::with_capacity(self.sources.len());
        for (n, source) in self.sources.iter().enumerate() {
            trial.sources[n].notice = Notice::NoneFound;
            trial.sources[n].crossed_out = false;
            let with = trial.judge();
            trial.sources[n].crossed_out = true;
            let without = trial.judge();
            trial.sources[n] = source.clone();

            let (mut falls, mut check) = (Vec::new(), Vec::new());
            for (before, after) in with.iter().zip(without) {
                if before.state == after.state {
                    continue;
                }
                match after.state {
                    State::Falls => falls.push(after.line),
                    _ => check.push(after.line),
                }
            }
            all.push(Leaning {
                source: source.id.clone(),
                falls,
                check,
            });
        }
        all.sort_by_key(|l| std::cmp::Reverse(l.falls.len() + l.check.len()));
        all
    }

    fn judge_line(&self, line: &Line, earlier: &[Standing]) -> Standing {
        let claims: Vec<&Claim> = line.claims.iter().filter_map(|id| self.claim(id)).collect();
        let backing: Vec<Backing> = claims.iter().map(|c| self.backing(c)).collect();

        let (mut left, mut gone) = (Vec::new(), Vec::new());
        for (claim, backing) in claims.iter().zip(&backing) {
            let list = if self.crossed_out(&claim.source_id) {
                &mut gone
            } else if *backing != Backing::None {
                &mut left
            } else {
                continue;
            };
            if !list.contains(&claim.source_id) {
                list.push(claim.source_id.clone());
            }
        }
        // Most lines rest on no other, so they don't need to look.
        let earlier = if line.rests_on.is_empty() {
            &[]
        } else {
            earlier
        };
        let under: Vec<&Standing> = earlier
            .iter()
            .filter(|s| line.rests_on.contains(&s.line) && s.state != State::Stands)
            .collect();
        let good = claims.is_empty() || backing.contains(&Backing::Good);
        let not_checked = !good && backing.contains(&Backing::NotChecked);

        let (state, reason) = if line.dropped {
            (State::Dropped, None)
        } else if claims.is_empty() && line.rests_on.is_empty() {
            (State::NoSource, None)
        } else if !claims.is_empty() && left.is_empty() {
            let reason = if gone.is_empty() {
                Reason::NotSupported
            } else {
                Reason::SourcesGone
            };
            (State::Falls, Some(reason))
        } else if !good && !not_checked {
            let reason = if backing.contains(&Backing::NotIndependent) {
                Reason::LeftNotIndependent
            } else {
                Reason::LeftRetracted
            };
            (State::CheckAgain, Some(reason))
        } else if under.iter().any(|s| s.state != State::NotChecked) {
            (State::CheckAgain, Some(Reason::LineChanged))
        } else if not_checked {
            (State::NotChecked, Some(Reason::LeftNotChecked))
        } else if !under.is_empty() {
            (State::NotChecked, Some(Reason::LineNotChecked))
        } else {
            (State::Stands, None)
        };

        let offer_suggestion = matches!(state, State::Falls | State::CheckAgain)
            && line.suggestion.as_ref().is_some_and(|new| {
                new.claims
                    .iter()
                    .all(|id| self.claim(id).map(|c| self.backing(c)) == Some(Backing::Good))
            });
        Standing {
            line: line.id.clone(),
            state,
            reason,
            left,
            gone,
            because: under.iter().map(|s| s.line.clone()).collect(),
            offer_suggestion,
        }
    }

    /// Whether this claim can carry a line now: it passed its check, and its
    /// source is not crossed out, retracted or leaning on one that is.
    pub fn holds(&self, claim_id: &str) -> bool {
        self.claim(claim_id)
            .is_some_and(|claim| self.backing(claim) == Backing::Good)
    }

    /// How well one claim still backs a line.
    fn backing(&self, claim: &Claim) -> Backing {
        let review = claim.review.as_ref();
        if self.crossed_out(&claim.source_id)
            || review.is_some_and(|r| r.verdict == Verdict::NotSupported)
        {
            return Backing::None;
        }
        if self.retracted(&claim.source_id) {
            return Backing::Retracted;
        }
        let first = review.and_then(|r| r.origin.as_deref());
        let repeats = first.is_some_and(|id| self.bad(id) || self.counts_a_bad_one(id));
        if repeats || self.counts_a_bad_one(&claim.source_id) {
            return Backing::NotIndependent;
        }
        match review.map(|r| r.verdict) {
            Some(Verdict::Supported) => Backing::Good,
            _ => Backing::NotChecked,
        }
    }

    /// Whether this source counted a crossed-out or retracted one, directly or
    /// through another.
    fn counts_a_bad_one(&self, id: &str) -> bool {
        let mut seen = vec![id];
        let mut at = 0;
        while at < seen.len() {
            for inside in self.source(seen[at]).iter().flat_map(|s| &s.includes) {
                if self.bad(inside) {
                    return true;
                }
                if !seen.contains(&inside.as_str()) {
                    seen.push(inside);
                }
            }
            at += 1;
        }
        false
    }

    /// Whether this source, or a source it includes directly or transitively,
    /// was retracted or is in doubt and has not been crossed out yet.
    fn has_unseen_retraction(&self, id: &str) -> bool {
        let mut seen = vec![id];
        let mut at = 0;
        while at < seen.len() {
            let Some(source) = self.source(seen[at]) else {
                at += 1;
                continue;
            };
            if source.crossed_out {
                at += 1;
                continue;
            }
            if matches!(source.notice, Notice::Retracted | Notice::Concern) {
                return true;
            }
            for inside in &source.includes {
                if !seen.contains(&inside.as_str()) {
                    seen.push(inside);
                }
            }
            at += 1;
        }
        false
    }

    fn claim(&self, id: &str) -> Option<&Claim> {
        find(&self.claims, id, |c| &c.id)
    }

    fn source(&self, id: &str) -> Option<&Source> {
        find(&self.sources, id, |s| &s.id)
    }

    fn bad(&self, id: &str) -> bool {
        self.crossed_out(id) || self.retracted(id)
    }

    fn crossed_out(&self, id: &str) -> bool {
        self.source(id).is_some_and(|s| s.crossed_out)
    }

    fn retracted(&self, id: &str) -> bool {
        self.source(id)
            .is_some_and(|s| s.notice == Notice::Retracted)
    }
}

/// `s12` is nearly always the 12th, so that place is tried before a search.
/// Judging a long draft looks up millions of these.
fn find<'a, T>(items: &'a [T], id: &str, id_of: impl Fn(&T) -> &String) -> Option<&'a T> {
    id.get(1..)
        .and_then(|n| n.parse::<usize>().ok()?.checked_sub(1))
        .and_then(|at| items.get(at))
        .filter(|item| id_of(item) == id)
        .or_else(|| items.iter().find(|item| id_of(item) == id))
}
