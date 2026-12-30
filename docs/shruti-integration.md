# How Shruti would use Kantha

A plan, not yet built: nothing in Shruti changes in this release. Kantha is shaped so that Shruti
can take it in without a model runtime in the hub and without a part ever waiting on it.

## What Shruti depends on

- `kantha-core`: the resolver, the attribution to parts and words, DER. Pure, no dependency, the
  same rules as `shruti-core`.
- `kantha-client`: the `Diarizer` trait and the supervised `Sidecar`. Std only.

The sidecar binary (`kantha-sidecar`) is deployed beside the hub, as the native recogniser worker
is, and named in the hub's settings. Without it the hub uses `NoDiarizer` and keeps the
recognisers' own diarization only.

## The three sources, as Shruti has them

| Source | Where it is in Shruti | Into Kantha as |
|---|---|---|
| Host labels (buttons) | a cut's `label`, kept on the part's phrase event | `Part { number, start, length, role: Some(label) }` |
| Recogniser diarization | the router (Setu) passes a member's speaker turns through, as the recogniser gave them ("Coming next" in `docs/host-api.md`: `turns: [{ fromWord, toWord, label, confidence? }]`) | `ScopedTurns { scope: part, turns }`, each word range turned into samples with the phrase's `times` |
| Kantha's own clustering and voiceprints | `Sidecar::diarize` per part, `session` = the dictation | `ScopedTurns { scope: session, turns }` and `VoiceMatch`es |

A recogniser's labels mean the same speaker only within one request, so their scope is the part
(or the request, when one request held several parts). The sidecar's labels hold for the whole
dictation, so their scope is the session.

## The flow, per part

1. The part is committed as today. Nothing below delays it: the phrase event goes out first.
2. While the part's sound is still held (it is released once the part is done, as today), the
   driver calls `diarize` with the part's samples, `start` = the part's first sample on the
   dictation's clock, `session` = a number for the dictation, the enrolled voices the host handed
   in for this dictation, and a budget (say 2 s). Any failure, `Unavailable` and `Busy` included,
   means "no turns from Kantha for this part"; the part is not retried and nothing waits.
3. The dictation's `Resolver` (one per dictation, kept beside it) resolves the part's evidence:
   its `Part` with the role, the recogniser's turns, Kantha's turns and matches.
4. `attribute_words` gives the phrase's word runs; `attribute_parts` its main speaker.
5. A new event, `speakers`, carries them for that part (see below). It is numbered and journalled
   like any other event, so it is replayed after a crash and pulled by the committer.
6. When the dictation ends, the driver calls `end_session`.

Because speaker numbers never change once given, a later `speakers` event never rewrites an earlier
one; at most it adds what a later part made known (a role linked to a voice, say) through
`Resolver::speakers`.

## What a phrase gains

```js
{ kind: "speakers", part: 4,
  speaker: 2,                                     // the speaker of most of the part, or null
  turns: [ { fromWord: 0, toWord: 6, speaker: 2, confidence: 912 },
           { fromWord: 7, toWord: 11, speaker: 1, confidence: 640 } ],
  people: [ { speaker: 1, role: "interviewer", enrolled: null },
            { speaker: 2, role: null, enrolled: "person-17" } ] }
```

- `speaker` is a number for this dictation, from 1, never reused; the host maps it to a person
  through `role` (its own button labels) or `enrolled` (its own ids), never through Kantha.
- `turns` are runs of words, the same shape as the recogniser turns Shruti plans to pass through,
  with Kantha's speaker numbers in place of the recogniser's labels. A word with no turn takes the
  part's speaker.
- Word ranges come from the phrase's `times` (`[{ from, to }]` on the dictation's sound clock):
  Kantha takes each word as `WordSpan { start: from - phrase.start, end: to - phrase.start }`.
  A phrase with no word times gets only `speaker`.
- A placement is unaffected: speakers are beside the words, never in them (guarantee 8 of Shruti
  holds: no word of Kantha's own).

## Precedence, as a host sees it

A button the person pressed always wins; then a recognised enrolled voice; then the recogniser's
diarization; then Kantha's own clustering. An anonymous label that falls mostly under a button or a
voice becomes that speaker for the rest of the dictation.

## Privacy

- Voiceprints are the host's. It gets one from `enroll` (with the person's consent), stores it as it
  stores other personal data, and hands it in when a dictation opens; Shruti passes it to the
  sidecar per call and keeps it only for the dictation's life, like its key terms.
- The sidecar keeps per session only running sums of anonymous speakers' features, forgotten at
  `end_session` or when evicted. No sound is kept anywhere.
- Speaker numbers, roles and enrolled ids are not text the person said; they may be logged by
  number, never with sound.

## Tula: scoring diarization

`shruti-tula` would depend on `kantha-core` and add, beside WER:

```rust
let reference = kantha_core::parse_rttm(&rttm_text, Some("talk-1"), 16_000)?;
let hypothesis: Vec<Segment> = turns.iter().map(Segment::from_turn).collect();
// 250 ms at 16 kHz; overlapped speech is counted for every speaker unless skipped.
let settings = DerSettings::default().with_collar_samples(4_000);
let scored = kantha_core::der(&reference, &hypothesis, settings)?;
scored.permille(); // whole-number thousandths, rounded once, as werPermille
```

A corpus sums with `Der::plus` (a micro-average), as Tula's `Corpus` does for words. The
JavaScript port of Tula would follow the same rules: whole samples, the exact one-to-one mapping,
half-up rounding.
