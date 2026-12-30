//! The WebAssembly edge: what JavaScript sees. JSON text in and out; a problem is thrown as a
//! JavaScript `Error`.

use wasm_bindgen::prelude::{JsError, wasm_bindgen};

use crate::adpcm;
use crate::lab::{self, Desk, Ear, JsEvidence, JsPart, JsResolvedTurn, JsSegment};

/// JSON text of a value.
fn json<T: serde::Serialize>(value: &T) -> Result<String, JsError> {
    serde_json::to_string(value).map_err(|problem| JsError::new(&problem.to_string()))
}

/// A value from JSON text.
fn read<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, JsError> {
    serde_json::from_str(text).map_err(|problem| JsError::new(&problem.to_string()))
}

/// A problem as a JavaScript error.
fn thrown(problem: String) -> JsError {
    JsError::new(&problem)
}

/// The samples of an ADPCM file.
#[wasm_bindgen]
pub fn decode(bytes: &[u8]) -> Result<Vec<i16>, JsError> {
    adpcm::decode(bytes).ok_or_else(|| JsError::new("decode: the file is cut short"))
}

/// The reference backend, as the sidecar would run it.
#[wasm_bindgen(js_name = Ear)]
pub struct WasmEar {
    ear: Ear,
}

#[wasm_bindgen(js_class = Ear)]
impl WasmEar {
    /// A backend with no voice enrolled and no session.
    #[wasm_bindgen(constructor)]
    pub fn new() -> WasmEar {
        WasmEar {
            ear: Ear::default(),
        }
    }

    /// Enrolls the voice `id` from its clip.
    pub fn enroll(&mut self, id: &str, pcm: &[i16]) -> Result<(), JsError> {
        self.ear.enroll(id, pcm).map_err(thrown)
    }

    /// Forgets the voice `id`.
    pub fn forget(&mut self, id: &str) {
        self.ear.forget(id);
    }

    /// The ids enrolled, as a JSON array.
    pub fn enrolled(&self) -> Result<String, JsError> {
        json(&self.ear.enrolled())
    }

    /// Diarizes one part starting at `start`; JSON `{clusters, matches}`.
    pub fn diarize(&mut self, session: u32, start: u32, pcm: &[i16]) -> Result<String, JsError> {
        let heard = self.ear.diarize(u64::from(session), u64::from(start), pcm);
        json(&heard.map_err(thrown)?)
    }

    /// Forgets a session.
    #[wasm_bindgen(js_name = endSession)]
    pub fn end_session(&mut self, session: u32) {
        self.ear.end_session(u64::from(session));
    }
}

impl Default for WasmEar {
    fn default() -> WasmEar {
        WasmEar::new()
    }
}

/// One resolver, for one run of the play.
#[wasm_bindgen(js_name = Desk)]
pub struct WasmDesk {
    desk: Desk,
}

#[wasm_bindgen(js_class = Desk)]
impl WasmDesk {
    /// A resolver joining one speaker's turns across `join_gap` samples.
    #[wasm_bindgen(constructor)]
    pub fn new(join_gap: u32) -> WasmDesk {
        WasmDesk {
            desk: Desk::new(u64::from(join_gap)),
        }
    }

    /// Resolves one call's evidence (JSON); JSON `{turns, speakers, conflicts, dropped}`.
    pub fn resolve(&mut self, evidence: &str) -> Result<String, JsError> {
        let evidence: JsEvidence = read(evidence)?;
        json(&self.desk.resolve(&evidence).map_err(thrown)?)
    }
}

/// The DER of two JSON segment lists, with a collar in samples; JSON.
#[wasm_bindgen]
pub fn score(reference: &str, hypothesis: &str, collar: u32) -> Result<String, JsError> {
    let reference: Vec<JsSegment> = read(reference)?;
    let hypothesis: Vec<JsSegment> = read(hypothesis)?;
    json(&lab::score(&reference, &hypothesis, u64::from(collar)).map_err(thrown)?)
}

/// The speaker of each line of a part: turns, the part and `[[start, end], …]` lines from the
/// part's start, as JSON; runs as JSON.
#[wasm_bindgen]
pub fn words(turns: &str, part: &str, lines: &str) -> Result<String, JsError> {
    let turns: Vec<JsResolvedTurn> = read(turns)?;
    let part: JsPart = read(part)?;
    let lines: Vec<(u64, u64)> = read(lines)?;
    json(&lab::words(&turns, &part, &lines).map_err(thrown)?)
}

/// The FNV-1a digest of a text, in hexadecimal.
#[wasm_bindgen]
pub fn digest(text: &str) -> String {
    lab::digest(text)
}
