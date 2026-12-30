//! A seeded property test of the resolver: random evidence of every kind, with random settings,
//! over several calls of one dictation. Whatever comes in, the resolver must not panic, must
//! give the same answer for the same evidence in any order, and must keep its promises about
//! the turns it gives. The generator is seeded, so a failure names a case that can be run again.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::too_many_lines,
    clippy::cognitive_complexity,
    clippy::wildcard_enum_match_arm,
    missing_docs,
    unused_results
)]

use std::collections::BTreeMap;

use kantha_core::{
    DerSettings, Evidence, Label, MergeSettings, Part, Permille, RawTurn, Resolution, Resolver,
    ScopedTurns, Segment, SpeakerId, VoiceMatch, der,
};

/// Cases run; each is a dictation of up to three calls.
const CASES: u64 = 400;

/// xorshift64*: small, seeded, the same on every machine.
struct Seeded(u64);

impl Seeded {
    fn below(&mut self, bound: u64) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) % bound.max(1)
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }

    /// A sample: mostly within a short clock, now and then at its very end.
    fn sample(&mut self) -> u64 {
        if self.chance(3) {
            u64::MAX - self.below(50)
        } else {
            self.below(2_000)
        }
    }

    fn span(&mut self) -> (u64, u64) {
        let start = self.sample();
        // Mostly forwards; sometimes empty or backwards, which must be dropped.
        let end = if self.chance(8) {
            start.saturating_sub(self.below(20))
        } else {
            start.saturating_add(1 + self.below(600))
        };
        (start, end)
    }

    fn confidence(&mut self) -> Option<Permille> {
        self.chance(70)
            .then(|| Permille::new(self.below(1_001) as u16).unwrap())
    }

    fn label(&mut self, names: &[&str]) -> Label {
        Label::new(names[self.below(names.len() as u64) as usize]).unwrap()
    }
}

/// The evidence of one call, owned.
#[derive(Clone)]
struct Call {
    parts: Vec<Part>,
    provider: Vec<ScopedTurns>,
    clusters: Vec<ScopedTurns>,
    matches: Vec<VoiceMatch>,
}

impl Call {
    fn evidence(&self) -> Evidence<'_> {
        Evidence::new()
            .with_parts(&self.parts)
            .with_provider(&self.provider)
            .with_clusters(&self.clusters)
            .with_matches(&self.matches)
    }

    /// The same evidence handed in in another order, every list reversed.
    fn reversed(&self) -> Call {
        let mut other = self.clone();
        other.parts.reverse();
        other.provider.reverse();
        other.clusters.reverse();
        other.matches.reverse();
        for scoped in other.provider.iter_mut().chain(other.clusters.iter_mut()) {
            scoped.turns.reverse();
        }
        other
    }

    /// The furthest any evidence reaches, so no turn may end beyond it.
    fn reach(&self) -> u64 {
        let turns = self
            .provider
            .iter()
            .chain(&self.clusters)
            .flat_map(|scoped| &scoped.turns)
            .map(|turn| turn.end);
        let matches = self.matches.iter().map(|found| found.end);
        let parts = self
            .parts
            .iter()
            .map(|part| part.start.saturating_add(part.length));
        turns.chain(matches).chain(parts).max().unwrap_or(0)
    }
}

fn scoped_turns(random: &mut Seeded, names: &[&str]) -> Vec<ScopedTurns> {
    (0..random.below(3))
        .map(|_| {
            let scope = random.below(3);
            let turns = (0..random.below(8))
                .map(|_| {
                    let (start, end) = random.span();
                    RawTurn {
                        start,
                        end,
                        label: random.label(names),
                        confidence: random.confidence(),
                    }
                })
                .collect();
            ScopedTurns { scope, turns }
        })
        .collect()
}

fn call(random: &mut Seeded) -> Call {
    let parts = (0..random.below(3))
        .map(|number| {
            let (start, end) = random.span();
            Part {
                number: number as u32,
                start,
                length: end.saturating_sub(start),
                role: random
                    .chance(60)
                    .then(|| random.label(&["host", "guest", "chair"])),
            }
        })
        .collect();
    let matches = (0..random.below(3))
        .map(|_| {
            let (start, end) = random.span();
            VoiceMatch {
                start,
                end,
                enrolled: random.label(&["alice", "bob"]),
                score: Permille::new(random.below(1_001) as u16).unwrap(),
            }
        })
        .collect();
    Call {
        parts,
        provider: scoped_turns(random, &["A", "B", "C"]),
        clusters: scoped_turns(random, &["s1", "s2", "s3", "s4"]),
        matches,
    }
}

fn settings(random: &mut Seeded) -> MergeSettings {
    MergeSettings::default()
        .with_join_gap_samples(random.below(3) * 50)
        .with_keep_overlap(random.chance(50))
}

/// The promises every resolution keeps, whatever the evidence.
fn check_turns(case: u64, call: &Call, resolution: &Resolution, settings: MergeSettings) {
    let turns = &resolution.turns;
    let reach = call.reach();
    for turn in turns {
        assert!(turn.start < turn.end, "case {case}: empty turn {turn:?}");
        assert!(
            turn.end <= reach,
            "case {case}: turn past the evidence {turn:?}"
        );
        assert!(turn.speaker.0 >= 1, "case {case}: speaker 0");
    }
    for pair in turns.windows(2) {
        let order = |turn: &kantha_core::Turn| (turn.start, turn.end, turn.speaker);
        assert!(
            order(&pair[0]) < order(&pair[1]),
            "case {case}: order {pair:?}"
        );
        if !settings.keep_overlap {
            assert!(
                pair[0].end <= pair[1].start,
                "case {case}: overlap {pair:?}"
            );
        }
    }
    let mut last_end: BTreeMap<SpeakerId, u64> = BTreeMap::new();
    for turn in turns {
        if let Some(end) = last_end.insert(turn.speaker, turn.end) {
            assert!(
                end <= turn.start,
                "case {case}: one speaker twice at once {turn:?}"
            );
        }
    }
}

/// Runs the calls of one dictation on a fresh resolver; the resolutions and the speakers known.
fn run(calls: &[Call], settings: MergeSettings) -> (Vec<Resolution>, Resolver) {
    let mut resolver = Resolver::new(settings);
    let resolutions = calls
        .iter()
        .filter_map(|call| resolver.resolve(&call.evidence()).ok())
        .collect();
    (resolutions, resolver)
}

// covers: REQ-KANTHA-060, REQ-KANTHA-001, REQ-KANTHA-017
#[test]
fn random_evidence_never_panics_and_always_gives_the_same_turns() {
    let mut random = Seeded(0x9e37_79b9_7f4a_7c15);
    for case in 0..CASES {
        let settings = settings(&mut random);
        let calls: Vec<Call> = (0..1 + random.below(3))
            .map(|_| call(&mut random))
            .collect();
        let (first, resolver) = run(&calls, settings);
        let (again, _) = run(&calls, settings);
        assert_eq!(first, again, "case {case}: not the same twice");
        let reversed: Vec<Call> = calls.iter().map(Call::reversed).collect();
        let (backwards, _) = run(&reversed, settings);
        assert_eq!(
            first, backwards,
            "case {case}: the order of evidence mattered"
        );
        assert_eq!(first.len(), calls.len(), "case {case}: a call failed");
        let mut known = 0;
        for (call, resolution) in calls.iter().zip(&first) {
            check_turns(case, call, resolution, settings);
            let most = resolution.turns.iter().map(|turn| turn.speaker.0).max();
            known = known.max(most.unwrap_or(0));
        }
        // Numbers are given 1, 2, 3, … and every number in a turn is a known speaker.
        let speakers = resolver.speakers();
        assert!(
            known as usize <= speakers.len(),
            "case {case}: unknown speaker"
        );
        for (index, speaker) in speakers.iter().enumerate() {
            assert_eq!(
                speaker.id,
                SpeakerId(index as u32 + 1),
                "case {case}: numbering"
            );
        }
        // A hypothesis scored against itself has no error, overlapped speech included.
        if let Some(last) = first.last() {
            let segments: Vec<Segment> = last.turns.iter().map(Segment::from_turn).collect();
            if let Ok(scored) = der(&segments, &segments, DerSettings::default()) {
                assert_eq!(scored.errors(), 0, "case {case}: DER against itself");
            }
        }
    }
}

// covers: REQ-KANTHA-060, REQ-KANTHA-005
#[test]
fn speakers_known_after_a_call_keep_their_number_and_names_in_every_later_call() {
    let mut random = Seeded(0x0123_4567_89ab_cdef);
    for case in 0..CASES {
        let settings = settings(&mut random);
        let mut resolver = Resolver::new(settings);
        let mut before = Vec::new();
        for _ in 0..4 {
            let call = call(&mut random);
            if resolver.resolve(&call.evidence()).is_err() {
                assert_eq!(
                    resolver.speakers(),
                    before,
                    "case {case}: a failure changed things"
                );
                continue;
            }
            let after = resolver.speakers();
            assert!(
                after.len() >= before.len(),
                "case {case}: a speaker was forgotten"
            );
            for (old, new) in before.iter().zip(&after) {
                assert_eq!(old.id, new.id, "case {case}: a number changed");
                // A role or an enrolled voice, once known, stays; an unknown one may be learnt.
                if old.role.is_some() {
                    assert_eq!(old.role, new.role, "case {case}: a role changed");
                }
                if old.enrolled.is_some() {
                    assert_eq!(old.enrolled, new.enrolled, "case {case}: a voice changed");
                }
            }
            before = after;
        }
    }
}
