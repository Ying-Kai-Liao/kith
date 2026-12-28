//! The cutover framework (M3-10a): ONE module-keyed way to move a part of Kith from its Python store to core.db, check it
//! answers the same, make the move one-way for the old readers, and go back. M3's lanes and M2's `authority` plug into it;
//! the framework's own tests use a fake module; the real ones are in [`modules`] (S1: `accounts`, `transcripts`) and
//! `authority` (M2-18a, `authority.rs`; the switch stays OFF).
//!
//! # A module
//! A [`Module`] is a name plus six hooks: `import` (idempotent; `--dry-run` gets no core; `--force`), `same_answer`
//! (differences, empty = same; callable on its own, before and after the tombstone), `tombstones` (the source files old
//! readers must stop trusting), `export_back` (write the source files again from core.db, keeping every revoke and key),
//! `restore_secrets` (write secrets back to the OS store: Keychain, DPAPI ...; run before the files so a file never
//! appears without its keys) and `live` (module-specific reasons not to roll back now). `depends_on` orders modules:
//! a step refuses until the dependencies are switched, a rollback refuses while a dependent is switched.
//! The cutover module name is the third column of `kernel/lib/core-switched.txt` for its verbs when there is one, else the `module` column (that is how the router
//! knows which switch to look at).
//!
//! # Operations (all idempotent, all under core.db's lifetime lock, so two shells or a daemon refuse instead of racing)
//! - `step`: refuse when the module says it is not ready (`step_refusal`, before anything is written) or unless dependencies
//!   are switched; take the old store's writer lock (`source_lock`, held to the end); `VACUUM INTO` snapshot (recorded, reused on resume); record
//!   `stepping`; `import`; `same_answer` must be empty or the step fails and stays `stepping` (Python is still the writer;
//!   re-run to resume, or roll back); write the marker (`marker.rs`); record `switched`; put the tombstones (a module that
//!   puts one earlier, in `before_tombstone` -- `claims`, `transcripts` -- has it already, and `reread` runs after it). The tombstone comes AFTER the record so a
//!   crash between them is repaired by running `step` again (the import cannot be re-run once its sources are gone, and
//!   need not be).
//! - `rollback`: refuse while a dependent is switched, or while a claim/take is live (any claim not ended, or the module's
//!   `live`) unless `--force`; record `rolling-back` (still closed to Python); `restore_secrets`; `export_back`; every
//!   tombstone must be gone; clear the record. A crash leaves `rolling-back`: re-run to finish. A `stepping` module has
//!   nothing to export (nothing was tombstoned): the record is just cleared.
//! - `status`; `check` (the pre-switch same-answer on its own, read-only, no lock, so it runs beside a daemon; on a switched
//!   module it says the core is the only store); [`may_serve`] / the `cutover.mayServe` row (read-only): the gate, see
//!   `same_answer.rs` (switch file + the marker `step` wrote in core.db + tombstones; a file can only deny). A `step` on a
//!   module with no file whose every tombstone names it and whose marker is in core.db records `switched` again without
//!   importing (a lost record). `restore_secrets` helpers (idempotent, never delete, split big values): `secrets_back.rs`.
//!
//! # State: one source of truth
//! [`state`]: a file per module in the core folder, readable by bash, Python and Rust without core.db (see there for why not
//! a table). The bash router refuses `KITH_CORE=python` for a switched module's verbs; the Python side reads tombstones
//! through `kernel/lib/kith_tombstone.py`.
//!
//! Unix only for now, like the imports it wraps (`Core::backup`).

use std::path::PathBuf;

use crate::db::{Core, MIGRATIONS};
use crate::error::{Error, Result};
use crate::layout::Layout;

pub(crate) mod authority;
pub(crate) mod authority_preflight;
#[cfg(test)]
mod authority_tests;
pub(crate) mod marker;
pub(crate) mod modules;
pub(crate) mod same_answer;
pub(crate) mod secrets_back;
pub(crate) mod state;
pub(crate) mod status;
#[cfg(test)]
mod status_tests;
#[cfg(test)]
mod tests;
pub(crate) mod tombstone;

pub(crate) use same_answer::Guard;
use state::{Phase, Switch};

/// Who asks, as a test says it (see [`Env::caller`]).
#[cfg(test)]
pub(crate) struct Caller {
    pub home: PathBuf,
    pub account: Option<PathBuf>,
    pub vars: std::collections::BTreeMap<String, String>,
}

/// Where a module's files are.
pub(crate) struct Env {
    pub machine: PathBuf,
    pub layout: Layout,
    /// Where the caller's auth.json and agent folders are, for the modules whose sources live there (`authority`). The
    /// daemon takes it from the request (the `home`, `kernel` and `env` the caller sends, as `people.*` does).
    pub ctx: Option<kith_kernel::secrets::Ctx>,
    /// `$KITH_STATE` (the session registry lives below it) and the home folder, for the modules that read more than the
    /// machine folder (transcripts). `new` leaves them empty: a module that needs them says so.
    pub state: Option<PathBuf>,
    pub home: PathBuf,
    /// The folders (agents, state ...), for the modules that read agents' files (schedules). `new` leaves them empty.
    pub paths: Option<kith_kernel::paths::Paths>,
    /// The host's `serve.db`, when a test keeps it elsewhere. `None`: the schedules module finds it (`$KITH_SERVE_DB`, else
    /// the host of this run, `modules::schedules::serve_db_of`) and reads the routines from it.
    pub serve_db: Option<PathBuf>,
    /// A test's own homes and variables for that lookup, in place of the process's.
    #[cfg(test)]
    pub caller: Option<Caller>,
}

impl Env {
    pub(crate) fn new(machine: &std::path::Path) -> Self {
        Self {
            machine: machine.to_path_buf(),
            layout: Layout::new(machine),
            ctx: None,
            state: None,
            home: machine.to_path_buf(),
            paths: None,
            serve_db: None,
            #[cfg(test)]
            caller: None,
        }
    }

    pub(crate) fn with_paths(paths: &kith_kernel::paths::Paths) -> Self {
        Self {
            state: Some(paths.state.clone()),
            home: paths.home.clone(),
            paths: Some(paths.clone()),
            ..Self::new(&paths.machine)
        }
    }

    pub(crate) fn with_ctx(mut self, ctx: kith_kernel::secrets::Ctx) -> Self {
        self.ctx = Some(ctx);
        self
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Opts {
    pub dry_run: bool,
    pub force: bool,
}

pub(crate) trait Module {
    fn name(&self) -> &'static str;
    /// Modules that must be switched first.
    fn depends_on(&self) -> &'static [&'static str] {
        &[]
    }
    /// The source files old readers must fail closed on after the switch.
    fn tombstones(&self, env: &Env) -> Vec<PathBuf>;
    /// Copies the sources into core.db; idempotent. `core` is `None` in a dry run (open nothing for writing).
    fn import(&self, env: &Env, core: Option<&mut Core>, opts: Opts) -> Result<Vec<String>>;
    /// The import invariant: the differences between core.db and the sources; empty = the same answer. Meaningful before the
    /// tombstone only (see `same_answer.rs`). Read-only, so it also runs while the daemon holds the core.
    fn same_answer(&self, env: &Env, db: &rusqlite::Connection) -> Result<Vec<String>>;
    /// Writes the source files again from core.db (over the tombstones), keeping every revoke and key.
    fn export_back(&self, env: &Env, core: &mut Core) -> Result<Vec<String>>;
    /// Writes secrets back to the OS secret store. Runs before `export_back`.
    fn restore_secrets(&self, _env: &Env, _core: &mut Core) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    /// Reasons this module must not be rolled back right now (besides live claims), e.g. a running host.
    fn live(&self, _env: &Env, _core: &Core) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    /// The import's digest, stored in the marker (informational: which import this switch stands for). Default none.
    fn digest(&self, _env: &Env, _db: &rusqlite::Connection) -> Result<String> {
        Ok(String::new())
    }
    /// The old store's own fingerprint beyond its files' inode/size/mtime (a database's `data_version`, the vault), for
    /// the opt-in guard: a changed fingerprint makes it re-run `same_answer`. Default none.
    fn fingerprint(&self, _env: &Env, _db: &rusqlite::Connection) -> Result<String> {
        Ok(String::new())
    }
    /// Whether a live conversation claim or take blocks this module's rollback (default yes).
    fn guards_claims(&self) -> bool {
        true
    }
    /// Why `step` must refuse right now (one line), checked before anything is read or written, so a refused step leaves no
    /// snapshot, record, marker or tombstone. Default: never. A module whose readers or writers are not all in the core yet
    /// says so here instead of switching.
    fn step_refusal(&self, _env: &Env) -> Option<String> {
        None
    }
    /// Why `rollback` must refuse right now (one line), checked before anything is read or written and NOT overridable by
    /// `--force` (unlike `live`): for a state a forced rollback cannot be safe against. Default: never.
    fn rollback_refusal(&self, _env: &Env) -> Option<String> {
        None
    }
    /// Whether `step --dry-run` still runs while `step_refusal` refuses (it reads and writes nothing, so a module that
    /// wants its import looked at before its lane exists says yes). A real step stays refused. Default: no.
    fn dry_run_despite_refusal(&self) -> bool {
        false
    }
    /// What `step` counts before it writes anything (the dry run prints it, a real step stops on it). `import` is the dry
    /// run's import result, or `None` for a real step. Read-only. Default: nothing to count.
    fn preflight(
        &self,
        _env: &Env,
        _import: Option<&Result<Vec<String>>>,
    ) -> Result<Option<authority_preflight::Preflight>> {
        Ok(None)
    }
    /// Informational lines `check` appends (never a difference, never counted). Default none.
    fn check_notes(&self, _env: &Env) -> Vec<String> {
        Vec::new()
    }
    /// The lock the old store's own writers take, held by `step` from the import through the tombstone: a write between
    /// the two would be lost, and a writer that checked the file before the tombstone and renames after it would put the
    /// old file back over the note. Waits for a writer, or fails with a clear error; the lock is let go when the step ends.
    fn source_lock(&self, _env: &Env) -> Result<Option<SourceLock>> {
        Ok(None)
    }
    /// What the marker also keeps of this import (stored beside it, removed with it): the rows that existed when the switch
    /// was made, for a rollback that must not give a row added since the keys of an older row with the same id. Read after
    /// the import, before the marker. Default none.
    fn seed(&self, _env: &Env, _db: &rusqlite::Connection) -> Result<Option<String>> {
        Ok(None)
    }
    /// Runs under the source lock, just before the tombstones are put: a module that recorded what its import read
    /// refuses here when a source changed since (a writer that does not take the lock), so the step never tombstones a
    /// file it did not import. Default: nothing to check.
    fn before_tombstone(&self, _env: &Env) -> Result<()> {
        Ok(())
    }
    /// [`Module::before_tombstone`] with the core in hand, run right after it and before the marker: a module whose
    /// `before_tombstone` already put its tombstone (`claims`, `transcripts`: the old readers fail closed from then on)
    /// re-reads its sources into core.db here, under the same locks. Default: nothing.
    fn reread(&self, _env: &Env, _core: &mut Core) -> Result<()> {
        Ok(())
    }
    /// Under the source lock, for a switched (or stepping-with-marker) record whose source is still a real file with no copy
    /// kept at the switch: is it exactly what the switch imported (`Imported`: finish only the tombstone, the core's newer
    /// rows stay), a file written since (`Changed`: import again), or a state no import can be told safe (`Refuse`)? Default:
    /// `Changed`, the old behaviour.
    fn switched_file(&self, _env: &Env, _db: &rusqlite::Connection) -> Result<SwitchedFile> {
        Ok(SwitchedFile::Changed)
    }
    /// Runs in `rollback` under the lifetime lock, before the live check: settles what a stopped world left behind (a claim whose
    /// process is gone) so the check counts only what is really live. Default: nothing.
    fn before_rollback(&self, _env: &Env, _core: &mut Core) -> Result<()> {
        Ok(())
    }
    /// Runs when a `stepping` module's step is cancelled (`rollback` of a step that never switched): undoes what a refused or
    /// crashed step already put in place before the marker (a file the old readers fail closed on). Default: nothing.
    fn cancel_step(&self, _env: &Env) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    /// The lock the old store's writers take, held by `rollback` from before the rolling-back record to the end: a
    /// refusal at the lock then writes nothing (no record, no secret restored). Default: none.
    fn rollback_lock(&self, _env: &Env) -> Result<Option<SourceLock>> {
        Ok(None)
    }
}

/// What [`Module::source_lock`] holds; dropping it lets the lock go.
pub(crate) type SourceLock = Box<dyn std::any::Any>;

/// The registered modules, in switch order (S1 here, then M4-5a's schedules; S2 claims+turns, S4 wake, S3 asks and S5 failover plug in after them,
/// and M2's `authority`, M2-18a: registered, switch off). Registered is not switched: nothing steps a module but `kith migrate step`.
pub(crate) fn registry() -> Vec<Box<dyn Module>> {
    vec![
        Box::new(modules::accounts::Accounts),
        Box::new(modules::transcripts::Transcripts),
        Box::new(modules::claims::Claims),
        Box::new(modules::schedules::Schedules::new()),
        Box::new(modules::wake::Wake::new()),
        Box::new(authority::AuthorityModule::real()),
    ]
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0))
}

fn find<'a>(reg: &'a [Box<dyn Module>], name: &str) -> Result<&'a dyn Module> {
    reg.iter()
        .find(|m| m.name() == name)
        .map(AsRef::as_ref)
        .ok_or_else(|| {
            let known: Vec<&str> = reg.iter().map(|m| m.name()).collect();
            Error::BadParams(if known.is_empty() {
                format!("cutover: no module \"{name}\" (no module has a cutover yet)")
            } else {
                format!(
                    "cutover: no module \"{name}\" (known: {})",
                    known.join(", ")
                )
            })
        })
}

fn phase_of(env: &Env, name: &str) -> Result<Option<Phase>> {
    Ok(state::read(&env.layout, name)?.map(|s| s.phase))
}

/// Takes the lifetime lock (a daemon or another shell refuses: stop it first).
fn lock(env: &Env) -> Result<Core> {
    crate::start_with(&env.layout, MIGRATIONS)
}

/// What `Module::switched_file` finds.
pub(crate) enum SwitchedFile {
    Imported,
    Changed,
    Refuse(String),
}

pub(crate) fn step(
    reg: &[Box<dyn Module>],
    env: &Env,
    name: &str,
    opts: Opts,
) -> Result<Vec<String>> {
    let m = find(reg, name)?;
    let refusal = m.step_refusal(env);
    if let Some(why) = &refusal
        && !(opts.dry_run && m.dry_run_despite_refusal())
    {
        return Err(Error::Refused(format!("cutover: {name}: {why}")));
    }
    // A damaged record is read as "no record" only for the repair below, under the locks; anything else about it refuses.
    let (cur, damaged) = match state::read(&env.layout, name) {
        Ok(c) => (c, None),
        Err(e @ Error::Refused(_)) if !opts.dry_run => (None, Some(e)),
        Err(e) => return Err(e),
    };
    let mut lines = Vec::new();
    if cur.as_ref().is_some_and(|s| s.phase == Phase::RollingBack) {
        return Err(Error::Refused(format!(
            "cutover: {name} is part-way through a rollback; finish it first (kith rollback {name})"
        )));
    }
    // A dry run that looks past a refusal says it, and stops short of the dependency check: the refusal is the reason.
    for dep in m.depends_on().iter().filter(|_| refusal.is_none()) {
        if phase_of(env, dep)? != Some(Phase::Switched) {
            return Err(Error::Refused(format!(
                "cutover: {name} needs {dep} switched first (kith migrate step {dep})"
            )));
        }
    }
    if opts.dry_run {
        let imp = m.import(env, None, opts);
        if let Some(p) = m.preflight(env, Some(&imp))? {
            if let Ok(l) = imp {
                lines.extend(l);
            }
            lines.extend(p.lines());
            if !p.ready() {
                return Err(Error::Refused(format!(
                    "cutover: {name}: dry run: not ready\n{}",
                    lines.join("\n")
                )));
            }
        } else {
            lines.extend(imp?);
        }
        lines.push(format!(
            "dry run: {name} is {}; nothing was changed",
            cur.map_or("not switched", |s| s.phase.word())
        ));
        lines.extend(refusal);
        return Ok(lines);
    }
    let mut core = lock(env)?;
    // Held to the end of the step: the import, the check, the marker, the record and the tombstones.
    let _source = m.source_lock(env)?;
    // A crash after the switched record and before the tombstones leaves the file a real auth.json that kith-auth still
    // writes (the host sees no tombstone, so it is unswitched). Those writes were never imported: step the module again
    // from the import, under the source lock this step holds, not over them.
    let cur = match cur {
        Some(s)
            if s.phase == Phase::Switched
                && m.tombstones(env)
                    .iter()
                    .any(|p| !tombstone::is_tombstone(p)) =>
        {
            // Only a real file with no copy kept at the switch is the half-step. A missing file, or a real one beside a
            // copy a finished tombstone kept (an old file put back), is something else: the record stays as it is.
            if let Some(p) = m.tombstones(env).into_iter().find(|p| {
                !tombstone::is_tombstone(p)
                    && (!tombstone::is_real(p) || tombstone::kept_since(p, s.at))
            }) {
                return Err(Error::Refused(if tombstone::is_real(&p) {
                    // The file may hold writes since the switch (kith-auth replaced it after the crash): putting the
                    // tombstone over it would lose them. Rollback leaves the real file, skips secrets and clears the marker.
                    format!(
                        "cutover: {name} is switched but {} is a real file beside the copy the switch kept (an old file put back, or one kith-auth wrote after a crash); nothing was changed and the record stays. If the file may hold changes since the switch, run `kith rollback {name}` first: it leaves the real file as it is and clears the marker. Put the tombstone back only if you know the file is older than the switch",
                        p.display()
                    )
                } else {
                    format!(
                        "cutover: {name} is switched but {} is missing; nothing was changed and the record stays. Put the tombstone back, or to take the file as it is run `kith rollback {name}`",
                        p.display()
                    )
                }));
            }
            // Every real file is the same as a copy kept since the switch (the crash came after the link): it holds exactly
            // what the switch imported, made under the source lock after the sha check. Nothing to import; the record
            // stays Switched and only the tombstone is finished below. Rows the core changed since are the newer side.
            if m.tombstones(env)
                .iter()
                .filter(|p| !tombstone::is_tombstone(p))
                .all(|p| tombstone::has_copy_since(p, s.at))
            {
                Some(s)
            } else {
                // The module may know the file is the one the switch imported (nothing to import, as with a kept copy), or
                // that neither side can be preferred; the refusal comes before the record moves to Stepping.
                match m.switched_file(env, core.conn())? {
                    SwitchedFile::Imported => Some(s),
                    SwitchedFile::Refuse(why) => {
                        return Err(Error::Refused(format!("cutover: {name}: {why}")));
                    }
                    SwitchedFile::Changed => {
                        let s = Switch {
                            phase: Phase::Stepping,
                            ..s
                        };
                        state::write(&env.layout, name, &s)?;
                        Some(s)
                    }
                }
            }
        }
        // A crash between the marker and the switched record leaves Stepping with this step's marker beside it: when the
        // source is still exactly what the marker's import read, it is a finished import, not one to run over the core.
        Some(s)
            if s.phase == Phase::Stepping
                && marker::read(core.conn(), name).is_some_and(|(at, _)| at == s.at)
                && matches!(m.switched_file(env, core.conn())?, SwitchedFile::Imported) =>
        {
            let s = Switch {
                phase: Phase::Switched,
                ..s
            };
            state::write(&env.layout, name, &s)?;
            Some(s)
        }
        c => c,
    };
    let mut snapshot = cur.as_ref().and_then(|s| s.snapshot.clone());
    // A finished switch whose record was lost or damaged: every tombstone names this module and the core holds the
    // marker. The sources are gone, so there is nothing to import; the record is written again and that is all.
    if cur.is_none() {
        let tombs = m.tombstones(env);
        let finished = marker::read(core.conn(), name).filter(|_| {
            !tombs.is_empty()
                && tombs
                    .iter()
                    .all(|p| tombstone::module_of(p).as_deref() == Some(name))
        });
        if finished.is_none()
            && let Some(e) = damaged
        {
            // A damaged record still counts as switched: nothing may step over it unless the tombstones and the marker
            // say the switch had finished.
            return Err(Error::Refused(format!(
                "{e}. Repair: if no source is a tombstone, remove the record ({}) and run `kith migrate step {name}` again. If the sources are tombstones but the core holds no marker, core.db was restored from before the switch: stop, do not step (restore a core.db from after it, or roll the sources back by hand)",
                state::path(&env.layout, name)?.display()
            )));
        }
        if let Some((at, _)) = finished {
            state::write(
                &env.layout,
                name,
                &Switch {
                    phase: Phase::Switched,
                    snapshot: None,
                    at,
                },
            )?;
            return Ok(vec![format!(
                "{name}: the switch had finished (tombstones in place, the core holds its marker); recorded as switched again, nothing imported"
            )]);
        }
    }
    if cur.as_ref().is_none_or(|s| s.phase == Phase::Stepping) {
        // One `at` for the whole step: the file's, and then the marker's.
        let at = cur.as_ref().map_or_else(now_secs, |s| s.at);
        // Before the snapshot and the record: a preflight that stops leaves nothing behind.
        if let Some(p) = m.preflight(env, None)?
            && !p.ready()
        {
            return Err(Error::Refused(format!(
                "cutover: {name}: preflight not ready; nothing was changed\n{}",
                p.lines().join("\n")
            )));
        }
        if snapshot.is_none() {
            let p = core.backup(&env.layout, &format!("cutover-{name}"))?;
            snapshot = Some(p.display().to_string());
            lines.push(format!("snapshot of core.db: {}", p.display()));
        }
        state::write(
            &env.layout,
            name,
            &Switch {
                phase: Phase::Stepping,
                snapshot: snapshot.clone(),
                at,
            },
        )?;
        lines.extend(m.import(env, Some(&mut core), opts)?);
        let c = same_answer::check(m, env, core.conn())?;
        if c.count > 0 {
            return Err(Error::Refused(format!(
                "cutover: {name}: the core's answers differ from the old store's ({} difference(s): {}); NOT switched, Python still writes. Fix and re-run `kith migrate step {name}`, or `kith rollback {name}`",
                c.count,
                c.first.join(" | ")
            )));
        }
        lines.push(format!("{name}: same answer as the old store"));
        // Before the marker and the switched record: a refusal here leaves the module stepping, so a rerun imports again.
        m.before_tombstone(env)?;
        m.reread(env, &mut core)?;
        let digest = m.digest(env, core.conn())?;
        let seed = m.seed(env, core.conn())?;
        marker::write(&mut core, name, at, &digest, seed.as_deref())?;
        state::write(
            &env.layout,
            name,
            &Switch {
                phase: Phase::Switched,
                snapshot,
                at,
            },
        )?;
    } else {
        lines.push(format!("{name} is already switched"));
    }
    for p in m.tombstones(env) {
        lines.push(tombstone::ensure(&p, name, now_secs())?);
    }
    lines.push(format!("{name}: switched"));
    Ok(lines)
}

pub(crate) fn rollback(
    reg: &[Box<dyn Module>],
    env: &Env,
    name: &str,
    opts: Opts,
) -> Result<Vec<String>> {
    let m = find(reg, name)?;
    let Some(cur) = state::read(&env.layout, name)? else {
        return Ok(vec![format!(
            "{name} is not switched: nothing to roll back"
        )]);
    };
    for other in reg.iter().filter(|o| o.depends_on().contains(&name)) {
        if phase_of(env, other.name())?.is_some() {
            return Err(Error::Refused(format!(
                "cutover: {} depends on {name} and is switched; roll it back first (kith rollback {})",
                other.name(),
                other.name()
            )));
        }
    }
    if let Some(why) = m.rollback_refusal(env) {
        return Err(Error::Refused(format!("cutover: {name}: {why}")));
    }
    let mut lines = Vec::new();
    let mut core = lock(env)?;
    if cur.phase == Phase::Stepping {
        // Nothing was tombstoned and Python never stopped writing; the imported rows stay (a re-step is idempotent).
        // A crash repair (S1) leaves a marker on a Stepping module; none must outlive the record.
        lines.extend(m.cancel_step(env)?);
        marker::clear(&mut core, name)?;
        state::clear(&env.layout, name)?;
        lines.push(format!("{name}: an unfinished step was cancelled"));
        return Ok(lines);
    }
    m.before_rollback(env, &mut core)?;
    let mut live = m.live(env, &core)?;
    if m.guards_claims() {
        let n: i64 = core.conn().query_row(
            "SELECT COUNT(*) FROM claims WHERE state != 'ended'",
            [],
            |r| r.get(0),
        )?;
        if n > 0 {
            live.push(format!("{n} conversation claim(s) or take(s) are live"));
        }
    }
    if !live.is_empty() {
        if !opts.force {
            return Err(Error::Refused(format!(
                "cutover: not rolling {name} back while: {}; end them, or use --force",
                live.join("; ")
            )));
        }
        lines.push(format!(
            "--force: rolling back although {}",
            live.join("; ")
        ));
    }
    let _source = m.rollback_lock(env)?;
    state::write(
        &env.layout,
        name,
        &Switch {
            phase: Phase::RollingBack,
            ..cur
        },
    )?;
    // export_back never replaces a real file: the rename is its last act, so a file that is not a tombstone means the
    // export finished (a crash before the record was cleared) or the switch never got to tombstone it. Either way
    // kith-auth may have written it since, and the core's older rows would undo that. The secrets are skipped too: the
    // sealed copy would bring back an item the owner deleted since.
    let tombs = m.tombstones(env);
    if !tombs.is_empty() && tombs.iter().all(|p| tombstone::is_real(p)) {
        lines.push(format!(
            "{name}: the source files are already real files; they are left as they are"
        ));
    } else {
        lines.extend(m.restore_secrets(env, &mut core)?);
        lines.extend(m.export_back(env, &mut core)?);
    }
    for p in tombs {
        if tombstone::is_tombstone(&p) {
            return Err(Error::Refused(format!(
                "cutover: {name}: export-back left a tombstone at {}; still rolling back (re-run `kith rollback {name}`)",
                p.display()
            )));
        }
    }
    marker::clear(&mut core, name)?;
    state::clear(&env.layout, name)?;
    lines.push(format!(
        "{name}: rolled back; Python reads its own files again"
    ));
    Ok(lines)
}

pub(crate) fn status(reg: &[Box<dyn Module>], env: &Env) -> Result<Vec<String>> {
    if reg.is_empty() {
        return Ok(vec!["no module has a cutover yet".into()]);
    }
    reg.iter()
        .map(|m| {
            let s = state::read(&env.layout, m.name())?;
            Ok(match s {
                None => format!("{}: not switched", m.name()),
                Some(s) => format!("{}: {} (since {})", m.name(), s.phase.word(), s.at),
            })
        })
        .collect()
}

/// The same-answer check on its own: one line per difference, or "same answer".
pub(crate) fn check(reg: &[Box<dyn Module>], env: &Env, name: &str) -> Result<Vec<String>> {
    let m = find(reg, name)?;
    if phase_of(env, name)? == Some(Phase::Switched) {
        return Ok(vec![format!(
            "{name}: switched: the core is the only store"
        )]);
    }
    // Read-only and without the lifetime lock, so it also answers while the daemon runs.
    let db = rusqlite::Connection::open_with_flags(
        &env.layout.db,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(|e| Error::Io(format!("cutover: core.db cannot be read here: {e}")))?;
    let c = same_answer::check(m, env, &db)?;
    let mut out = if c.count == 0 {
        vec![format!("{name}: same answer")]
    } else {
        let mut o = vec![format!("{name}: {} difference(s)", c.count)];
        o.extend(c.first);
        o
    };
    out.extend(m.check_notes(env));
    Ok(out)
}

/// The env opt-in for a module: `KITH_CORE_<MODULE>=1` (dashes become underscores). Read here and nowhere else; it goes at
/// M2-24.
///
/// It is read in the daemon's own environment, not the caller's: a standalone daemon that was not started with the
/// variable fails closed (no opt-in), whatever the host that asks has set.
fn opt_in_env(name: &str) -> bool {
    let var = format!("KITH_CORE_{}", name.to_ascii_uppercase().replace('-', "_"));
    std::env::var(var).is_ok_and(|v| v == "1")
}

/// `cutover.mayServe`: the gate as a read-only row (see `same_answer::may_serve`).
pub(crate) fn serve_json(
    reg: &[Box<dyn Module>],
    env: &Env,
    db: &rusqlite::Connection,
    name: &str,
    opt_in: bool,
    guard: &Guard,
) -> Result<serde_json::Value> {
    let m = find(reg, name)?;
    let s = guard.may_serve(m, env, db, opt_in);
    Ok(serde_json::json!({"ok": s.ok, "warning": s.warning}))
}

pub(crate) fn call_may_serve(core: &Core, params: &serde_json::Value) -> Result<serde_json::Value> {
    static GUARD: std::sync::OnceLock<Guard> = std::sync::OnceLock::new();
    let name = params
        .get("module")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| Error::BadParams("cutover.mayServe: module is required".into()))?;
    let folders = core.folders().ok_or_else(|| {
        Error::NotServed("kith-core: this core was opened without its folders".into())
    })?;
    // The caller's view of the folders (`home`, `kernel`, `env` of the params, as `people.*` reads them) goes in the ctx:
    // a module whose sources are the caller's own files (auth.json) is asked about those; the marker stays the daemon's.
    // No call here goes through `packages::run_call`, so the cache has nothing validated for it: the ctx reads the disk. No
    // cutover module asks for a package fact (only auth.json and the serve folder), so nothing is read under the lock.
    let mut ctx = crate::authority::call::ctx_of(core, params)?;
    ctx.packages = kith_kernel::secrets::Packages::Disk;
    serve_json(
        &registry(),
        &Env::with_paths(folders).with_ctx(ctx),
        core.conn(),
        name,
        opt_in_env(name),
        GUARD.get_or_init(Guard::default),
    )
}

/// `kith kernel cutover ...`: `step MODULE [--dry-run] [--force]`, `rollback MODULE [--force]`, `status`, `check MODULE`,
/// `modules`.
pub(crate) fn run(
    paths: &kith_kernel::paths::Paths,
    kernel: &std::path::Path,
    args: &[String],
) -> Result<Vec<String>> {
    lines_of(run_outcome(paths, kernel, args)?)
}

/// Like [`run`], with the exit code and the stderr lines: the `status` variants answer by exit code (`status.rs`).
pub(crate) fn run_outcome(
    paths: &kith_kernel::paths::Paths,
    kernel: &std::path::Path,
    args: &[String],
) -> Result<status::Outcome> {
    let env = Env::with_paths(paths).with_ctx(crate::authority::call::ctx_from(
        paths,
        kernel.to_path_buf(),
    ));
    run_outcome_with(&registry(), &env, args)
}

/// An outcome that says no, as the error the line-returning callers (the daemon's step, the tests) expect.
fn lines_of(o: status::Outcome) -> Result<Vec<String>> {
    if o.code == 0 {
        Ok(o.out)
    } else {
        Err(Error::Refused(
            o.err
                .into_iter()
                .chain(o.out)
                .collect::<Vec<_>>()
                .join("\n"),
        ))
    }
}

pub(crate) fn run_with(reg: &[Box<dyn Module>], env: &Env, args: &[String]) -> Result<Vec<String>> {
    lines_of(run_outcome_with(reg, env, args)?)
}

pub(crate) fn run_outcome_with(
    reg: &[Box<dyn Module>],
    env: &Env,
    args: &[String],
) -> Result<status::Outcome> {
    // `status` with arguments is the gate's question (MODULE, --json, --require); bare `status` stays as it was.
    if let [verb, rest @ ..] = args
        && verb == "status"
        && !rest.is_empty()
    {
        return status::run(reg, env, rest);
    }
    Ok(status::Outcome {
        out: run_lines(reg, env, args)?,
        ..Default::default()
    })
}

fn run_lines(reg: &[Box<dyn Module>], env: &Env, args: &[String]) -> Result<Vec<String>> {
    let usage = || {
        Error::BadParams(
            "usage: cutover step MODULE [--dry-run] [--force] | rollback MODULE [--force] | status [MODULE] [--json] [--require FILE] | check MODULE | modules"
                .into(),
        )
    };
    let (verb, rest) = args.split_first().ok_or_else(usage)?;
    let mut opts = Opts::default();
    let mut words = Vec::new();
    for a in rest {
        match a.as_str() {
            "--dry-run" if verb == "step" => opts.dry_run = true,
            "--force" if verb == "step" || verb == "rollback" => opts.force = true,
            w if w.starts_with("--") => return Err(usage()),
            w => words.push(w),
        }
    }
    match (verb.as_str(), words.as_slice()) {
        ("step", [m]) => step(reg, env, m, opts),
        ("rollback", [m]) => rollback(reg, env, m, opts),
        ("check", [m]) => check(reg, env, m),
        ("status", []) => status(reg, env),
        ("modules", []) => Ok(reg.iter().map(|m| m.name().to_owned()).collect()),
        _ => Err(usage()),
    }
}

/// Whether the authority switch is taken. A switch file that cannot be read counts as taken: the caller uses this to
/// refuse more, never less (a run token's person unknown to core.db is let through only before the authority switch).
pub(crate) fn authority_switched(layout: &Layout) -> bool {
    state::read(layout, "authority").map_or(true, |s| s.is_some_and(|s| s.phase == Phase::Switched))
}
