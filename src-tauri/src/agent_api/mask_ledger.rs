//! The mask slot ledger (PR12 leg A, design §2): the durable slot table the buffer
//! doors sit on — `deas-agent-masks.json` in app-data, the idempotency
//! ledger's exact atomic staging + rename idiom, one process-level gate, the
//! corrupt-file fail-closed posture. Leg A landed the MODULE; leg B (the door
//! family) wires it onto the wire: the three /v1/masks doors, the queue door's
//! slot-form resolution + `lastUsedBy` stamp, and [`MaskLedger::write_guarded`] —
//! the door's ONE-GATE write (PR12 decisions 3+4): the target-slot resolution,
//! the door's liveness/swept inspections and the slot law all run under a single
//! gate hold, inside the spool's bench window, exactly as the bench precedent
//! proved the check-against-mutation race must be closed.
//!
//! The buffer shape (design §2 + PR12 decision 1): 10 slots per lane (`inpaint`,
//! `regional`), each slot naming a legal mask PLACEMENT — `deas-masks/<uuid>.png`
//! (the stock seam's form) or `deas-masks/<sha256>.png` (the content-addressed
//! form: ten jobs reusing three masks are three files, and the name IS the
//! provenance). A write to an occupied slot REPLACES that slot's record; there is
//! no cross-slot age eviction — the cap IS the slot count. A write with no chosen
//! slot takes the LOWEST FREE slot, else replaces the OLDEST record. Two slots may
//! share one placement: content addressing dedupes the FILES, never the slots.
//!
//! The age field is the record's `created_at` — the same epoch-millis clock as the
//! idempotency ledger's `atMs` and the spool's row stamps
//! ([`super::spool::now_ms`]) — and it is stamped at the WRITE, so a replacement
//! record ages fresh. Two records written in the same millisecond tie-break on
//! storage order (earliest first). `lastUsedBy` is informational: leg B's queue
//! door stamps the row that last used a slot; it never drives replacement.
//!
//! The law lives at the WRITE (the defaults-sheet lesson): a record is held to the
//! compiler's own value law when it lands — the placement must pass
//! [`crate::jobs::mask_name`], the `sha256` field [`crate::jobs::sha256_hex`] —
//! and a corrupt, wrong-version or law-violating file is reported naming the path,
//! never hand-repaired. The slot law (range 1..=10, one record per slot) re-runs
//! at the read too, so a hand-edited file fails closed before leg B's door logic
//! ever sees it.
//!
//! The gate pattern is the spool's (PR12 decision 4, `spool::with_bench_window`):
//! check-and-mutate under ONE gate. [`MaskLedger::set`] reads, applies the slot
//! law and rewrites atomically under a single gate hold; [`MaskLedger::with_window`]
//! exposes that same hold over the records for a check that must be atomic against
//! them. Leg B's door pairs the two gates in the fixed order the bench precedent
//! proved: the live-row liveness check AND the slot write run inside the SPOOL's
//! window, and `set`'s ledger hold serializes concurrent mask writes against each
//! other. Neither gate is reentrant — a closure must never call back into the
//! ledger whose gate it holds.

// Leg A lands the module ahead of the doors (leg B wires them); until then nothing
// outside this module's own tests calls it, so the lint is silenced deliberately and
// documented rather than accidentally — the same posture [`super::fill_plane`] carries.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};

use super::errors::{ApiError, ErrorKind};
use super::spool::now_ms;

/// The durable ledger file, beside the spool/guard/cycle/idempotency files in app-data.
pub(crate) const FILE: &str = "deas-agent-masks.json";
/// The ledger file schema version; only this one is understood.
pub(crate) const LEDGER_VERSION: u32 = 1;
/// The slots one lane holds (design §2: "10 temporary masks each for regional
/// prompting and inpainting"); the cap IS the slot count — there is no eviction
/// beyond it, because a write never touches another slot's record.
pub(crate) const SLOTS_PER_LANE: u8 = 10;

/// One of the two buffer lanes (design §2). Wire words are lowercase and closed:
/// an unknown lane word fails the file parse, which is the fail-closed posture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum MaskLane {
    Inpaint,
    Regional,
}

/// The closed lane vocabulary as wire words, one home (leg B): every door surface
/// that names a lane — the `POST /v1/masks` query, the `GET /v1/masks/{lane}/{slot}`
/// path segment, the `mask:<lane>/<slot>` row form — parses through
/// [`lane_from_word`], so the vocabulary cannot drift between the doors.
pub(crate) const MASK_LANES: [&str; 2] = ["inpaint", "regional"];

/// The lane law as wire text: the closed lowercase vocabulary, nothing else.
pub(crate) fn lane_from_word(word: &str) -> Option<MaskLane> {
    match word {
        "inpaint" => Some(MaskLane::Inpaint),
        "regional" => Some(MaskLane::Regional),
        _ => None,
    }
}

/// The slot law as wire text: an integer 1..=[`SLOTS_PER_LANE`] in CANONICAL form
/// — no leading zero, no sign, no whitespace (the house exact-match idiom the mode
/// and kind words carry). `?slot=03` and `?slot=+3` refuse; `?slot=3` lands.
pub(crate) fn slot_from_text(text: &str) -> Option<u8> {
    let value: u8 = text.parse().ok()?;
    if (1..=SLOTS_PER_LANE).contains(&value) && value.to_string() == text {
        Some(value)
    } else {
        None
    }
}

/// One ledger row: the slot's placement and the facts the upload law reported.
/// Wire names are camelCase (`createdAt`, `lastUsedBy`); `lastUsedBy` rides only
/// once a row has used the slot.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MaskRecord {
    pub(crate) lane: MaskLane,
    /// 1..=[`SLOTS_PER_LANE`], inclusive.
    pub(crate) slot: u8,
    /// The placement name: `deas-masks/<uuid>.png` or `deas-masks/<sha256>.png`
    /// (held to [`crate::jobs::mask_name`] at the write).
    pub(crate) placement: String,
    /// The placement's byte count, as the upload law reported it.
    pub(crate) bytes: u64,
    /// The placement's content hash: 64 lowercase hex digits (held to
    /// [`crate::jobs::sha256_hex`] at the write).
    pub(crate) sha256: String,
    /// Epoch millis of the write — the age field: lowest free, else oldest.
    pub(crate) created_at: u64,
    /// The row that last used the slot, once one has (leg B stamps it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) last_used_by: Option<String>,
}

/// The file shape: `{version, rows}` exactly like the idempotency ledger's.
#[derive(Debug, Serialize, Deserialize)]
struct LedgerFile {
    version: u32,
    rows: Vec<MaskRecord>,
}

/// The durable ledger handle: app-data location plus the one mutation gate. Cheap
/// to share; leg B wires one instance per plane (the idempotency ledger's posture).
#[derive(Debug)]
pub(crate) struct MaskLedger {
    app_data: PathBuf,
    gate: Mutex<()>,
}

impl MaskLedger {
    /// Points a ledger at an app-data directory — the same seam the idempotency
    /// ledger's handle takes (`deas-agent-idempotency.json` rides it too). Touches
    /// nothing; an absent file is the empty ledger, created on the first write.
    pub(crate) fn new(app_data: &Path) -> Self {
        Self {
            app_data: app_data.to_path_buf(),
            gate: Mutex::new(()),
        }
    }

    /// The record one slot holds, read under the gate. `Ok(None)` is the honest
    /// miss (the slot is free); `Err` names the corrupt or unreadable file so the
    /// door can answer the fail-closed posture instead of treating corruption as
    /// empty. The (lane, slot) pair is unique by law, so a forward find is the
    /// whole lookup.
    ///
    /// # Errors
    ///
    /// Reports an unreadable, unparseable, wrong-version or law-violating file
    /// naming the path, exactly as [`super::idempotency::Ledger::lookup`] does.
    pub(crate) fn lookup(&self, lane: MaskLane, slot: u8) -> Result<Option<MaskRecord>, String> {
        let _gate = self.lock_gate();
        let rows = self.read_rows()?;
        Ok(rows
            .into_iter()
            .find(|row| row.lane == lane && row.slot == slot))
    }

    /// Every record in storage order, both lanes. Leg B's listing door derives the
    /// free-slot table from this (the full table is 20 slots; never cap-truncated —
    /// the cap IS 20 records).
    pub(crate) fn records(&self) -> Result<Vec<MaskRecord>, String> {
        let _gate = self.lock_gate();
        self.read_rows()
    }

    /// The slot law as one check-and-mutate under a single gate hold (PR12
    /// decision 4): read, resolve the slot, apply the write law, atomic rewrite.
    ///
    /// `slot` `None` takes the auto law — the LOWEST FREE slot of the lane, else
    /// the OLDEST record's slot (age = [`MaskRecord::created_at`]; storage order
    /// breaks a same-millisecond tie, earliest first). `Some(slot)` must be
    /// 1..=[`SLOTS_PER_LANE`] and either replaces that slot's record or lands in
    /// the free slot; a write NEVER touches a different slot and NEVER grows the
    /// lane past the cap (a full lane's only law is replace-the-oldest).
    ///
    /// The record is held to the compiler's own value law at the write:
    /// `placement` must pass [`crate::jobs::mask_name`], `sha256`
    /// [`crate::jobs::sha256_hex`]. The replacement record carries a fresh
    /// `created_at` and no `lastUsedBy` — new bytes age fresh.
    ///
    /// # Errors
    ///
    /// Reports an out-of-range slot, an illegal placement or hash, a corrupt file
    /// or a write failure; on any of those the target keeps its previous bytes.
    pub(crate) fn set(
        &self,
        lane: MaskLane,
        slot: Option<u8>,
        placement: &str,
        bytes: u64,
        sha256: &str,
    ) -> Result<MaskRecord, String> {
        validate_write_laws(lane, slot, placement, sha256)?;
        let _gate = self.lock_gate();
        let mut rows = self.read_rows()?;
        let resolved: u8 = match slot {
            Some(slot) => slot,
            None => resolve_auto_slot(&rows, lane),
        };
        let fresh = apply_write(&mut rows, lane, resolved, placement, bytes, sha256);
        self.write_rows(&rows)?;
        Ok(fresh)
    }

    /// The door's ONE-GATE write (PR12 decisions 3+4, leg B): resolve the target
    /// slot (chosen, else [`resolve_auto_slot`]), run the door's `inspect` against
    /// the target's CURRENT record, then apply the write law — ALL under one gate
    /// hold, so a concurrent mask write can never slip between the check and the
    /// write. The door calls this inside the spool's `with_bench_window`, pairing
    /// the gates in the fixed order the bench precedent proved: the liveness check
    /// AND the write serialize against queue appends on the spool gate, and against
    /// each other on this gate. `inspect` must not call back into this ledger (the
    /// gate is not reentrant) and must not call back into the spool.
    ///
    /// `inspect` receives `Some(record)` when the target slot is OCCUPIED (the
    /// live-row guard and the swept-slot rule read the record's placement from it)
    /// and `None` for a free target (the auto law's lowest-free arm, or a chosen
    /// free slot). Its `Err` refuses the whole write verbatim — the typed
    /// `maskSlotBusy` 409 and the fail-closed shelf refusals ride through the gate
    /// unchanged — and the ledger keeps its previous bytes.
    ///
    /// # Errors
    ///
    /// `bodyInvalid` for a law violation (slot outside 1..=[`SLOTS_PER_LANE`],
    /// illegal placement or hash — the same words [`Self::set`] refuses with),
    /// `maintenanceActive` for an unreadable, corrupt or unwritable ledger (the
    /// fail-closed posture, naming the path), and `inspect`'s own error verbatim.
    pub(crate) fn write_guarded(
        &self,
        lane: MaskLane,
        slot: Option<u8>,
        placement: &str,
        bytes: u64,
        sha256: &str,
        inspect: impl FnOnce(Option<&MaskRecord>) -> Result<(), ApiError>,
    ) -> Result<MaskRecord, ApiError> {
        if let Err(problem) = validate_write_laws(lane, slot, placement, sha256) {
            return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(problem));
        }
        let _gate = self.lock_gate();
        let mut rows = self.read_rows().map_err(|problem| {
            ApiError::new(ErrorKind::MaintenanceActive).with_hint(format!(
                "the mask slot ledger is unreadable and the door will not guess a slot: {problem}; an operator must repair or remove {FILE}"
            ))
        })?;
        let resolved: u8 = match slot {
            Some(slot) => slot,
            None => resolve_auto_slot(&rows, lane),
        };
        let target = rows
            .iter()
            .find(|row| row.lane == lane && row.slot == resolved)
            .cloned();
        inspect(target.as_ref())?;
        let fresh = apply_write(&mut rows, lane, resolved, placement, bytes, sha256);
        self.write_rows(&rows).map_err(|problem| {
            ApiError::new(ErrorKind::MaintenanceActive).with_hint(format!(
                "the mask slot ledger write failed; operator attention required: {problem}"
            ))
        })?;
        Ok(fresh)
    }

    /// Stamps the row that last used the slot (leg B's queue door; the ledger
    /// never invents a user). An unknown slot is an honest no-op, exactly as the
    /// idempotency ledger's `mark_terminal` is for an unkeyed cycle — and a slot
    /// already stamped with the same row is a no-op too (no pointless rewrite).
    /// The stamp never touches `created_at`: the age is the placement's age.
    ///
    /// # Errors
    ///
    /// Reports a corrupt file or a write failure, as [`Self::set`].
    pub(crate) fn mark_used(&self, lane: MaskLane, slot: u8, row_id: &str) -> Result<(), String> {
        let _gate = self.lock_gate();
        let mut rows = self.read_rows()?;
        let Some(position) = rows
            .iter()
            .position(|row| row.lane == lane && row.slot == slot)
        else {
            return Ok(());
        };
        if rows[position].last_used_by.as_deref() == Some(row_id) {
            return Ok(());
        }
        rows[position].last_used_by = Some(row_id.to_owned());
        self.write_rows(&rows)
    }

    /// The ledger's serialized window — the spool's `with_bench_window` pattern
    /// (PR12 decision 4) applied to this ledger's own file: the records are read
    /// AND `run` executes under the SAME single gate every mutation takes, so a
    /// check paired with it cannot race the write it guards. `run` must not call
    /// back into this ledger (the gate is not reentrant), exactly as the bench
    /// window's closure must not call back into the spool.
    pub(crate) fn with_window<T>(&self, run: impl FnOnce(&[MaskRecord]) -> T) -> Result<T, String> {
        let _gate = self.lock_gate();
        let rows = self.read_rows()?;
        Ok(run(&rows))
    }

    /// The ledger file path.
    fn path(&self) -> PathBuf {
        self.app_data.join(FILE)
    }

    /// Takes the mutation gate, recovering a poisoned guard (the spool's law: the
    /// guarded data is file-backed and re-read per operation, so a panicked holder
    /// strands nothing); no guard is ever held across an `await`.
    fn lock_gate(&self) -> MutexGuard<'_, ()> {
        self.gate
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Reads and validates the rows. Caller holds the gate. An absent file is the
    /// empty ledger; anything unreadable, unparseable or foreign-version, or
    /// holding a record the slot law forbids (a slot outside 1..=10, two records
    /// on one slot), is an error naming the path — fail-closed, never repaired.
    fn read_rows(&self) -> Result<Vec<MaskRecord>, String> {
        let path = self.path();
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(format!("read {}: {error}", path.display())),
        };
        let file: LedgerFile = serde_json::from_slice(&bytes)
            .map_err(|error| format!("parse {}: {error}", path.display()))?;
        if file.version != LEDGER_VERSION {
            return Err(format!(
                "validate {}: version {} is not supported (expected {LEDGER_VERSION})",
                path.display(),
                file.version
            ));
        }
        // The slot law re-runs at the read: a hand-edited file that breaks it fails
        // closed here rather than leaking the violation into leg B's door logic.
        let mut seen: Vec<(MaskLane, u8)> = Vec::new();
        for row in &file.rows {
            if row.slot == 0 || row.slot > SLOTS_PER_LANE {
                return Err(format!(
                    "validate {}: slot {} is outside 1..={SLOTS_PER_LANE}",
                    path.display(),
                    row.slot
                ));
            }
            if seen.contains(&(row.lane, row.slot)) {
                return Err(format!(
                    "validate {}: lane {} slot {} holds two records",
                    path.display(),
                    lane_word(row.lane),
                    row.slot
                ));
            }
            seen.push((row.lane, row.slot));
        }
        Ok(file.rows)
    }

    /// Rewrites the whole file atomically: staging file in app-data, then rename
    /// over the target. Caller holds the gate. Mirrors
    /// [`super::idempotency::Ledger`] exactly (staging name carries the process id;
    /// the target keeps its previous bytes on any failure).
    fn write_rows(&self, rows: &[MaskRecord]) -> Result<(), String> {
        let path = self.path();
        let staging = path.with_file_name(format!("{FILE}.{}.tmp", std::process::id()));
        let file = LedgerFile {
            version: LEDGER_VERSION,
            rows: rows.to_vec(),
        };
        let bytes = serde_json::to_vec_pretty(&file)
            .map_err(|error| format!("serialize {FILE}: {error}"))?;
        let result = std::fs::write(&staging, &bytes)
            .map_err(|error| format!("write {}: {error}", staging.display()))
            .and_then(|()| {
                std::fs::rename(&staging, &path)
                    .map_err(|error| format!("rename onto {}: {error}", path.display()))
            });
        if result.is_err() {
            // Best-effort cleanup of the staging file; the target keeps its previous bytes.
            let _ = std::fs::remove_file(&staging);
        }
        result
    }
}

/// The write law's grammar walls, one home ([`MaskLedger::set`] and
/// [`MaskLedger::write_guarded`] both run them before any gate): the slot range,
/// the widened `mask_name` placement grammar and the `sha256_hex` field law. The
/// error text is the refusal's own — the doors surface it verbatim.
fn validate_write_laws(
    lane: MaskLane,
    slot: Option<u8>,
    placement: &str,
    sha256: &str,
) -> Result<(), String> {
    if let Some(slot) = slot {
        if slot == 0 || slot > SLOTS_PER_LANE {
            return Err(format!(
                "mask slot {slot} is outside 1..={SLOTS_PER_LANE} for lane {}",
                lane_word(lane)
            ));
        }
    }
    if !crate::jobs::mask_name(placement) {
        return Err(format!(
            "placement '{placement}' is not a legal mask placement (deas-masks/<uuid>.png or deas-masks/<sha256>.png)"
        ));
    }
    if !crate::jobs::sha256_hex(sha256) {
        return Err(format!("sha256 '{sha256}' is not 64 lowercase hex digits"));
    }
    Ok(())
}

/// The auto-slot law, one home (PR12 decision 2): the LOWEST FREE slot of the
/// lane, else the OLDEST record's slot — the smallest `created_at`, storage order
/// breaking a same-millisecond tie. There is no other eviction law. `set` and
/// `write_guarded` both resolve through here, so the two write paths can never
/// disagree about the target.
fn resolve_auto_slot(rows: &[MaskRecord], lane: MaskLane) -> u8 {
    let occupied: Vec<u8> = rows
        .iter()
        .filter(|row| row.lane == lane)
        .map(|row| row.slot)
        .collect();
    match (1..=SLOTS_PER_LANE).find(|candidate| !occupied.contains(candidate)) {
        Some(free) => free,
        // No free slot: replace the OLDEST record of the lane.
        None => {
            rows.iter()
                .enumerate()
                .filter(|(_, row)| row.lane == lane)
                .min_by(|(left_i, left), (right_i, right)| {
                    left.created_at
                        .cmp(&right.created_at)
                        .then(left_i.cmp(right_i))
                })
                .expect("a full lane holds at least one record")
                .1
                .slot
        }
    }
}

/// The write law's mutation, one home: replace the target slot's record or land
/// the free one — never another slot, never a second record on one slot. The
/// replacement record carries a fresh `created_at` and no `lastUsedBy` (new bytes
/// age fresh). Caller holds the gate.
fn apply_write(
    rows: &mut Vec<MaskRecord>,
    lane: MaskLane,
    slot: u8,
    placement: &str,
    bytes: u64,
    sha256: &str,
) -> MaskRecord {
    let fresh = record(lane, slot, placement, bytes, sha256, now_ms());
    match rows
        .iter()
        .position(|row| row.lane == lane && row.slot == slot)
    {
        Some(position) => rows[position] = fresh.clone(),
        None => rows.push(fresh.clone()),
    }
    fresh
}

/// One record, stamped at the write (a replacement carries a fresh `created_at`
/// and no `lastUsedBy`).
fn record(
    lane: MaskLane,
    slot: u8,
    placement: &str,
    bytes: u64,
    sha256: &str,
    at: u64,
) -> MaskRecord {
    MaskRecord {
        lane,
        slot,
        placement: placement.to_owned(),
        bytes,
        sha256: sha256.to_owned(),
        created_at: at,
        last_used_by: None,
    }
}

/// The lane's wire word — the closed vocabulary's own spelling, for refusal text
/// and for the queue door's `lastUsedBy` stamp (leg B).
pub(crate) fn lane_word(lane: MaskLane) -> &'static str {
    match lane {
        MaskLane::Inpaint => "inpaint",
        MaskLane::Regional => "regional",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The stock seam's uuid form — legal, unchanged by PR12.
    const UUID_PLACEMENT: &str = "deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png";
    /// The content-addressed form: 64 lowercase hex digits.
    const HASH_PLACEMENT: &str =
        "deas-masks/9f2c6b1d4e7a8053c1b9d6f0e2a4c7891b3d5f0a2c4e6b8d0f1a3c5e7b9d1f3a.png";
    const HASH_A: &str = "9f2c6b1d4e7a8053c1b9d6f0e2a4c7891b3d5f0a2c4e6b8d0f1a3c5e7b9d1f3a";
    const HASH_B: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const SHA_ZEROS: &str = "0000000000000000000000000000000000000000000000000000000000000000";
    /// 63 zeros: one digit short of the law.
    const SHA_63_ZEROS: &str = "000000000000000000000000000000000000000000000000000000000000000";
    /// 64 hex digits, uppercase: not the minted form.
    const SHA_UPPER: &str = "9F2C6B1D4E7A8053C1B9D6F0E2A4C7891B3D5F0A2C4E6B8D0F1A3C5E7B9D1F3A";
    /// 64 chars, the first not a hex digit.
    const SHA_NON_HEX: &str = "z9f2c6b1d4e7a8053c1b9d6f0e2a4c7891b3d5f0a2c4e6b8d0f1a3c5e7b9d1f3";
    /// The content-addressed placements for the two hash constants above.
    const HASH_A_PLACEMENT: &str =
        "deas-masks/9f2c6b1d4e7a8053c1b9d6f0e2a4c7891b3d5f0a2c4e6b8d0f1a3c5e7b9d1f3a.png";
    const HASH_B_PLACEMENT: &str =
        "deas-masks/0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef.png";

    fn ledger_in(dir: &Path) -> MaskLedger {
        MaskLedger::new(dir)
    }

    fn file_json(dir: &tempfile::TempDir) -> serde_json::Value {
        serde_json::from_str(
            &std::fs::read_to_string(dir.path().join(FILE)).expect("ledger written"),
        )
        .expect("valid json")
    }

    /// Separate consecutive writes so `created_at` strictly increases — the
    /// inputs.rs fixture idiom: the age order is real, not clock-tie luck.
    fn tick() {
        std::thread::sleep(std::time::Duration::from_millis(2));
    }

    #[test]
    fn absent_file_is_the_empty_ledger_and_reads_never_create_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let ledger = ledger_in(dir.path());
        assert_eq!(
            ledger.lookup(MaskLane::Inpaint, 1).expect("empty read"),
            None
        );
        assert!(ledger.records().expect("empty read").is_empty());
        assert!(
            !dir.path().join(FILE).exists(),
            "a read never creates the file"
        );
    }

    #[test]
    fn a_chosen_free_slot_inserts_a_record_the_wire_shape_pins() {
        let dir = tempfile::tempdir().expect("tempdir");
        let ledger = ledger_in(dir.path());
        let written = ledger
            .set(MaskLane::Inpaint, Some(3), HASH_PLACEMENT, 4321, HASH_A)
            .expect("first write");
        assert_eq!(written.lane, MaskLane::Inpaint);
        assert_eq!(written.slot, 3);
        assert_eq!(written.placement, HASH_PLACEMENT);
        assert_eq!(written.bytes, 4321);
        assert_eq!(written.sha256, HASH_A);
        assert!(written.created_at > 0, "the write stamps the clock");
        assert_eq!(written.last_used_by, None);
        let found = ledger
            .lookup(MaskLane::Inpaint, 3)
            .expect("readable")
            .expect("row");
        assert_eq!(found, written);
        // An honest miss is a miss: other slots and the other lane stay empty.
        assert!(ledger
            .lookup(MaskLane::Inpaint, 4)
            .expect("readable")
            .is_none());
        assert!(ledger
            .lookup(MaskLane::Regional, 3)
            .expect("readable")
            .is_none());
        // The wire shape: camelCase names, version 1, no lastUsedBy while unused.
        let file = file_json(&dir);
        assert_eq!(file["version"], LEDGER_VERSION);
        let row = &file["rows"][0];
        assert_eq!(row["lane"], "inpaint");
        assert_eq!(row["slot"], 3);
        assert_eq!(row["placement"], HASH_PLACEMENT);
        assert_eq!(row["bytes"], 4321);
        assert_eq!(row["sha256"], HASH_A);
        assert!(row["createdAt"].as_u64().is_some_and(|ms| ms > 0));
        assert!(row.get("lastUsedBy").is_none());
    }

    #[test]
    fn both_placement_forms_are_legal_the_widened_grammar_rides_into_the_ledger() {
        // PR12 decision 1: the ledger holds both mask placement forms, because the
        // ledger's write law IS the widened `mask_name` grammar.
        let dir = tempfile::tempdir().expect("tempdir");
        let ledger = ledger_in(dir.path());
        ledger
            .set(MaskLane::Inpaint, Some(1), UUID_PLACEMENT, 10, HASH_A)
            .expect("uuid form");
        ledger
            .set(MaskLane::Regional, Some(1), HASH_PLACEMENT, 20, HASH_B)
            .expect("content-addressed form");
        assert_eq!(
            ledger
                .lookup(MaskLane::Inpaint, 1)
                .expect("readable")
                .expect("row")
                .placement,
            UUID_PLACEMENT
        );
        assert_eq!(
            ledger
                .lookup(MaskLane::Regional, 1)
                .expect("readable")
                .expect("row")
                .placement,
            HASH_PLACEMENT
        );
    }

    #[test]
    fn a_write_to_an_occupied_slot_replaces_only_that_slot() {
        let dir = tempfile::tempdir().expect("tempdir");
        let ledger = ledger_in(dir.path());
        let first = ledger
            .set(MaskLane::Inpaint, Some(2), UUID_PLACEMENT, 10, HASH_A)
            .expect("first");
        tick();
        let second = ledger
            .set(MaskLane::Inpaint, Some(2), HASH_PLACEMENT, 20, HASH_B)
            .expect("replacement");
        assert_eq!(second.slot, 2, "the replacement keeps the slot");
        assert_ne!(second.created_at, first.created_at, "new bytes age fresh");
        assert_eq!(second.placement, HASH_PLACEMENT);
        assert_eq!(second.sha256, HASH_B);
        // The replaced record is gone, not kept beside it.
        let rows = ledger.records().expect("readable");
        assert_eq!(rows.len(), 1, "replace, never append: {rows:?}");
        assert_eq!(rows[0], second);
        // A different slot of the same lane is untouched by the law.
        ledger
            .set(MaskLane::Inpaint, Some(7), UUID_PLACEMENT, 30, HASH_A)
            .expect("sibling slot");
        let rows = ledger.records().expect("readable");
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().any(|row| row.slot == 2 && row.sha256 == HASH_B));
        assert!(rows.iter().any(|row| row.slot == 7 && row.sha256 == HASH_A));
    }

    #[test]
    fn auto_slot_takes_the_lowest_free() {
        let dir = tempfile::tempdir().expect("tempdir");
        let ledger = ledger_in(dir.path());
        for expected in [1_u8, 2, 3] {
            let written = ledger
                .set(MaskLane::Inpaint, None, HASH_PLACEMENT, 10, HASH_A)
                .expect("auto write");
            assert_eq!(written.slot, expected, "lowest free fills in order");
        }
        // A chosen slot out of the free run does not block the auto law's order.
        ledger
            .set(MaskLane::Inpaint, Some(5), HASH_PLACEMENT, 10, HASH_A)
            .expect("chosen write");
        let written = ledger
            .set(MaskLane::Inpaint, None, HASH_PLACEMENT, 10, HASH_A)
            .expect("auto write again");
        assert_eq!(written.slot, 4, "slot 4 is the lowest free, not slot 6");
    }

    #[test]
    fn auto_slot_on_a_full_lane_replaces_the_oldest_record() {
        let dir = tempfile::tempdir().expect("tempdir");
        let ledger = ledger_in(dir.path());
        // Fill every slot, oldest first (strictly increasing created_at).
        for slot in 1..=SLOTS_PER_LANE {
            ledger
                .set(MaskLane::Inpaint, Some(slot), HASH_PLACEMENT, 10, HASH_A)
                .expect("fill");
            tick();
        }
        tick();
        let written = ledger
            .set(MaskLane::Inpaint, None, HASH_PLACEMENT, 99, HASH_B)
            .expect("auto write on a full lane");
        assert_eq!(written.slot, 1, "the oldest record's slot is replaced");
        assert_eq!(written.sha256, HASH_B);
        let rows = ledger.records().expect("readable");
        assert_eq!(rows.len(), SLOTS_PER_LANE as usize, "the cap holds");
        // The replacement is in slot 1 exactly once; slots 2..10 are untouched.
        assert_eq!(
            rows.iter().filter(|row| row.slot == 1).count(),
            1,
            "replace, never duplicate: {rows:?}"
        );
        assert!(rows.iter().all(|row| row.slot == 1 || row.sha256 == HASH_A));
    }

    #[test]
    fn lanes_hold_their_own_ten_slots() {
        let dir = tempfile::tempdir().expect("tempdir");
        let ledger = ledger_in(dir.path());
        for slot in 1..=SLOTS_PER_LANE {
            ledger
                .set(MaskLane::Inpaint, Some(slot), HASH_PLACEMENT, 10, HASH_A)
                .expect("fill inpaint");
        }
        // The regional lane is independent: its lowest free is slot 1.
        let written = ledger
            .set(MaskLane::Regional, None, UUID_PLACEMENT, 20, HASH_B)
            .expect("regional auto");
        assert_eq!(written.slot, 1);
        let rows = ledger.records().expect("readable");
        assert_eq!(rows.len(), SLOTS_PER_LANE as usize + 1);
        assert_eq!(
            rows.iter()
                .filter(|row| row.lane == MaskLane::Inpaint)
                .count(),
            SLOTS_PER_LANE as usize
        );
    }

    #[test]
    fn out_of_range_slots_refuse_before_any_file_touch() {
        let dir = tempfile::tempdir().expect("tempdir");
        let ledger = ledger_in(dir.path());
        for bad in [0_u8, SLOTS_PER_LANE + 1, 200] {
            let problem = ledger
                .set(MaskLane::Inpaint, Some(bad), HASH_PLACEMENT, 10, HASH_A)
                .expect_err("the slot law is closed");
            assert!(problem.contains("1..=10"), "{problem}");
        }
        assert!(
            !dir.path().join(FILE).exists(),
            "a refused write never creates the file"
        );
    }

    #[test]
    fn illegal_placements_and_hashes_refuse_at_the_write() {
        let dir = tempfile::tempdir().expect("tempdir");
        let ledger = ledger_in(dir.path());
        for (placement, sha, word) in [
            ("deas-inputs/pic.png", HASH_A, "placement"),
            ("deas-masks/short.png", HASH_A, "placement"),
            ("deas-masks/x.png", HASH_A, "placement"),
            (
                "3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png",
                HASH_A,
                "placement",
            ),
            (HASH_PLACEMENT, SHA_63_ZEROS, "sha256"),
            (HASH_PLACEMENT, SHA_UPPER, "sha256"),
            (HASH_PLACEMENT, SHA_NON_HEX, "sha256"),
        ] {
            let problem = ledger
                .set(MaskLane::Inpaint, Some(1), placement, 10, sha)
                .expect_err("the write law is the compiler's value law");
            assert!(problem.contains(word), "{problem}");
        }
        assert!(
            !dir.path().join(FILE).exists(),
            "a refused write never creates the file"
        );
        // A refused write over an existing ledger leaves the bytes untouched.
        ledger
            .set(MaskLane::Inpaint, Some(1), HASH_PLACEMENT, 10, HASH_A)
            .expect("legal write");
        let before = std::fs::read(dir.path().join(FILE)).expect("ledger");
        assert!(ledger
            .set(MaskLane::Inpaint, Some(1), "deas-masks/x.png", 10, HASH_A)
            .is_err());
        assert_eq!(
            std::fs::read(dir.path().join(FILE)).expect("ledger"),
            before,
            "a failed write never rewrites a ledger the door already trusted"
        );
    }

    #[test]
    fn mark_used_stamps_the_row_and_unknown_slots_are_honest_no_ops() {
        let dir = tempfile::tempdir().expect("tempdir");
        let ledger = ledger_in(dir.path());
        let written = ledger
            .set(MaskLane::Inpaint, Some(1), HASH_PLACEMENT, 10, HASH_A)
            .expect("write");
        ledger
            .mark_used(MaskLane::Inpaint, 1, "row-a")
            .expect("stamp");
        let row = ledger
            .lookup(MaskLane::Inpaint, 1)
            .expect("readable")
            .expect("row");
        assert_eq!(row.last_used_by.as_deref(), Some("row-a"));
        assert_eq!(
            row.created_at, written.created_at,
            "the stamp never touches the age"
        );
        // Re-stamping the same row is a no-op, not a rewrite.
        ledger
            .mark_used(MaskLane::Inpaint, 1, "row-a")
            .expect("no-op");
        assert_eq!(
            ledger
                .lookup(MaskLane::Inpaint, 1)
                .expect("readable")
                .expect("row"),
            row
        );
        // An unknown slot (either lane) is an honest no-op, never an error.
        ledger
            .mark_used(MaskLane::Inpaint, 2, "row-b")
            .expect("no-op");
        ledger
            .mark_used(MaskLane::Regional, 1, "row-b")
            .expect("no-op");
        assert_eq!(ledger.records().expect("readable").len(), 1);
        // The stamp rides the wire once set.
        ledger
            .mark_used(MaskLane::Inpaint, 1, "row-c")
            .expect("restamp");
        let row = file_json(&dir)["rows"][0].clone();
        assert_eq!(row["lastUsedBy"], "row-c");
    }

    #[test]
    fn corrupt_foreign_and_law_violating_files_are_reported_never_repaired() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(FILE);
        std::fs::write(&path, "{ not json").expect("fixture write");
        let ledger = ledger_in(dir.path());
        let problem = ledger.records().expect_err("corrupt must error");
        assert!(
            problem.contains(FILE),
            "the problem names the file: {problem}"
        );
        assert!(
            !problem.contains("lookup"),
            "the refusal text is the reader's own"
        );
        assert_eq!(
            std::fs::read_to_string(&path).expect("still there"),
            "{ not json",
            "a failed read never touches bytes"
        );
        // A foreign version is the same honest refusal (fail-closed, no repair).
        std::fs::write(&path, r#"{"version": 99, "rows": []}"#).expect("fixture write");
        assert!(ledger.records().is_err(), "version 99 is refused");
        // The slot law re-runs at the read: an out-of-range slot and a duplicated
        // (lane, slot) pair each fail closed.
        let base = serde_json::json!({"lane":"inpaint","slot":3,"placement":"deas-masks/x.png","bytes":1,"sha256":SHA_ZEROS,"createdAt":1});
        for rows in [
            serde_json::json!({"version":1,"rows":[{"lane":"inpaint","slot":0,"placement":"deas-masks/x.png","bytes":1,"sha256":SHA_ZEROS,"createdAt":1}]}),
            serde_json::json!({"version":1,"rows":[{"lane":"inpaint","slot":11,"placement":"deas-masks/x.png","bytes":1,"sha256":SHA_ZEROS,"createdAt":1}]}),
            serde_json::json!({"version":1,"rows":[base.clone(), base.clone()]}),
        ] {
            std::fs::write(&path, rows.to_string()).expect("fixture write");
            let problem = ledger.records().expect_err("the slot law fails closed");
            assert!(problem.contains("validate"), "{problem}");
        }
        // An unknown lane word fails the parse — the closed vocabulary holds.
        std::fs::write(
            &path,
            r#"{"version":1,"rows":[{"lane":"studio","slot":1,"placement":"deas-masks/x.png","bytes":1,"sha256":"0000000000000000000000000000000000000000000000000000000000000000","createdAt":1}]}"#,
        )
        .expect("fixture write");
        assert!(ledger.records().is_err(), "the lane vocabulary is closed");
    }

    #[test]
    fn with_window_sees_the_records_under_the_one_gate() {
        let dir = tempfile::tempdir().expect("tempdir");
        let ledger = ledger_in(dir.path());
        ledger
            .set(MaskLane::Inpaint, Some(1), UUID_PLACEMENT, 10, HASH_A)
            .expect("set a");
        ledger
            .set(MaskLane::Regional, Some(2), HASH_PLACEMENT, 20, HASH_B)
            .expect("set b");
        let seen = ledger
            .with_window(|rows| {
                rows.iter()
                    .map(|row| (row.lane, row.slot))
                    .collect::<Vec<_>>()
            })
            .expect("window");
        assert_eq!(
            seen,
            vec![(MaskLane::Inpaint, 1), (MaskLane::Regional, 2)],
            "storage order rides the window"
        );
        // A corrupt file refuses through the window exactly as it does through lookup.
        std::fs::write(dir.path().join(FILE), "{ not json").expect("fixture write");
        assert!(ledger.with_window(|rows| rows.len()).is_err());
    }

    /// The closed lane vocabulary and the canonical slot text (leg B's parsers):
    /// every door surface — the POST query, the byte-door path segment, the row's
    /// slot form — parses through these two, so the vocabulary cannot drift.
    #[test]
    fn the_lane_and_slot_parsers_hold_the_closed_vocabularies() {
        for word in ["inpaint", "regional"] {
            assert!(lane_from_word(word).is_some(), "{word} is a lane");
        }
        for word in ["INPAINT", "Inpaint", "studio", "mask", "", "inpaints"] {
            assert!(lane_from_word(word).is_none(), "{word:?} is outside");
        }
        for slot in 1..=SLOTS_PER_LANE {
            assert_eq!(slot_from_text(&slot.to_string()), Some(slot));
        }
        for text in ["0", "11", "200", "03", "+3", " 3", "3 ", "abc", "", "-1"] {
            assert!(slot_from_text(text).is_none(), "{text:?} is outside");
        }
    }

    /// write_guarded: the target view rides the inspection, the inspection's Err
    /// refuses the whole write verbatim (the ledger keeps its bytes), and the gate
    /// releases after a refusal so the next writer lands.
    #[test]
    fn write_guarded_runs_the_inspection_under_the_write_and_refuses_whole() {
        let dir = tempfile::tempdir().expect("tempdir");
        let ledger = ledger_in(dir.path());
        // A free target: the inspection sees None, the record lands.
        let first = ledger
            .write_guarded(
                MaskLane::Inpaint,
                Some(3),
                HASH_PLACEMENT,
                4321,
                HASH_A,
                |target| {
                    assert!(target.is_none(), "a free slot holds no record");
                    Ok(())
                },
            )
            .expect("first guarded write");
        assert_eq!(first.slot, 3);
        // An occupied target: the inspection sees the CURRENT record.
        tick();
        ledger
            .write_guarded(
                MaskLane::Inpaint,
                Some(3),
                HASH_B_PLACEMENT,
                99,
                HASH_B,
                |target| {
                    let target = target.expect("the occupied slot rides the inspection");
                    assert_eq!(target.placement, HASH_PLACEMENT);
                    assert_eq!(target.sha256, HASH_A);
                    Ok(())
                },
            )
            .expect("replacement guarded write");
        let rows = ledger.records().expect("readable");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].sha256, HASH_B, "the record was replaced");
        // The inspection's Err refuses the whole write VERBATIM: the previous
        // bytes stay, and the gate releases (the next writer lands).
        let refusal = ApiError::new(ErrorKind::MaskSlotBusy).with_hint("slot held");
        let problem = ledger
            .write_guarded(
                MaskLane::Inpaint,
                Some(3),
                HASH_A_PLACEMENT,
                55,
                HASH_A,
                |_| Err(refusal),
            )
            .expect_err("the inspection refuses");
        assert_eq!(problem.clone().reason(), "maskSlotBusy");
        assert_eq!(problem.body_json()["hint"], "slot held");
        let rows = ledger.records().expect("readable");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].sha256, HASH_B, "a refused write keeps the bytes");
        let after = ledger
            .write_guarded(
                MaskLane::Inpaint,
                Some(4),
                UUID_PLACEMENT,
                7,
                HASH_A,
                |_| Ok(()),
            )
            .expect("the gate released after the refusal");
        assert_eq!(after.slot, 4);
    }

    /// write_guarded carries the same slot law as set(): auto = lowest free else
    /// oldest, a chosen occupied slot replaces only that slot, and the law
    /// violations answer bodyInvalid with set()'s own words.
    #[test]
    fn write_guarded_carries_the_same_slot_law_as_set() {
        let dir = tempfile::tempdir().expect("tempdir");
        let ledger = ledger_in(dir.path());
        // Auto on an empty lane: the lowest free.
        let written = ledger
            .write_guarded(MaskLane::Regional, None, UUID_PLACEMENT, 10, HASH_A, |_| {
                Ok(())
            })
            .expect("auto write");
        assert_eq!(written.slot, 1);
        // A full lane: the oldest record's slot is replaced, never another.
        for slot in 2..=SLOTS_PER_LANE {
            ledger
                .set(MaskLane::Regional, Some(slot), UUID_PLACEMENT, 10, HASH_A)
                .expect("fill");
            tick();
        }
        tick();
        let written = ledger
            .write_guarded(MaskLane::Regional, None, HASH_PLACEMENT, 99, HASH_B, |_| {
                Ok(())
            })
            .expect("full-lane write");
        assert_eq!(written.slot, 1, "the oldest record's slot is replaced");
        let rows = ledger.records().expect("readable");
        assert_eq!(rows.len(), SLOTS_PER_LANE as usize, "the cap holds");
        // The law violations refuse with the words set() carries.
        let problem = ledger
            .write_guarded(
                MaskLane::Inpaint,
                Some(0),
                HASH_PLACEMENT,
                10,
                HASH_A,
                |_| Ok(()),
            )
            .expect_err("the slot range is closed");
        assert_eq!(problem.body_json()["reason"], "bodyInvalid");
        assert!(
            problem.body_json()["hint"]
                .as_str()
                .is_some_and(|hint| hint.contains("1..=10")),
            "{problem:?}"
        );
        let problem = ledger
            .write_guarded(
                MaskLane::Inpaint,
                Some(1),
                "deas-masks/x.png",
                10,
                HASH_A,
                |_| Ok(()),
            )
            .expect_err("the placement law is the compiler's");
        assert_eq!(problem.body_json()["reason"], "bodyInvalid");
        assert!(
            dir.path().join(FILE).exists(),
            "the legal writes landed the file"
        );
    }

    /// write_guarded's fail-closed posture: a corrupt ledger file refuses naming
    /// the path (maintenanceActive, the plane's word for a store it will not
    /// guess about), and a law violation never touches the file.
    #[test]
    fn write_guarded_fails_closed_on_a_corrupt_ledger() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join(FILE), "{ not json").expect("fixture write");
        let ledger = ledger_in(dir.path());
        let problem = ledger
            .write_guarded(
                MaskLane::Inpaint,
                Some(1),
                HASH_PLACEMENT,
                10,
                HASH_A,
                |_| Ok(()),
            )
            .expect_err("corrupt refuses");
        assert_eq!(problem.clone().reason(), "maintenanceActive");
        assert!(
            problem.body_json()["hint"]
                .as_str()
                .is_some_and(|hint| hint.contains(FILE)),
            "the refusal names the file: {problem:?}"
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join(FILE)).expect("still there"),
            "{ not json",
            "a failed write never touches bytes"
        );
    }
}
