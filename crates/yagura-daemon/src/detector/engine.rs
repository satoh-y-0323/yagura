//! State detection state machine and its async driver.
//!
//! The pipeline is `raw judgement -> debounce -> confirmed status`:
//!
//! - the *raw judgement* is what the current evidence says right now. It is
//!   re-derived on every event and is allowed to flap (spinners, partial
//!   repaints);
//! - the *confirmed status* only follows a raw judgement that has held for
//!   `confirm_ms`, and is the sole thing published to the rest of the daemon.
//!
//! [`DetectionEngine`] is a synchronous state machine driven by explicit
//! calls: it owns no task and reads the clock only through
//! `tokio::time::Instant`, so its time-dependent behavior stays reproducible
//! under `tokio::time::pause()`. It does not parse output itself: it reads the
//! copy of the window's own screen ([`SharedCopy`]), and is told when output
//! has reached it. [`DetectorHandle`] is the thin async wrapper
//! that owns one engine in a driver task, sleeps until the engine's next
//! deadline and republishes confirmed-status changes.
//!
//! Every judgement is fail-safe: anything the evidence does not positively
//! explain resolves to [`WindowStatus::Unknown`] rather than an optimistic
//! `Idle`/`Running` guess.

use std::cmp::Reverse;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tokio::sync::{mpsc, watch};
use tokio::time::Instant;
use tracing::Instrument;
use yagura_protocol::{DetectedStatus, UnknownReason, WindowStatus};

use crate::DaemonConfig;
use crate::detector::definition::{Definition, Region, Rule, TurnEndKey};
use crate::detector::reading::{self, CopyCounts, InputLine, SharedCopy};
use crate::detector::source::TurnReport;
use crate::handoff;
use crate::input_encode::NamedPress;

/// The outcome of one raw-judgement evaluation.
enum RawJudgement {
    /// The evidence resolves to this status.
    Status(DetectedStatus),
    /// The evidence produces nothing new, so the previous raw judgement (and
    /// the debounce progress it accumulated) is kept. Only the
    /// `window_ms <= t < after_ms` region of a definition that opted into
    /// *both* time-based judgements does this, which is what bridges activity
    /// to quiescence without passing through `Unknown`.
    Hold,
}

/// What the detector should assume about the output an input write produces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputEcho {
    /// The write is interactive line editing: it is expected to produce
    /// nothing but its own echo.
    EchoOnly,
    /// The write may start work (a submitted line, the daemon moving the CLI
    /// on, an interrupt): its output stays activity evidence.
    MayStartWork,
}

/// How long output must stop before a turn a `Running` report opened counts
/// as over. Measured output gaps inside a turn whose screen shows no footer of
/// its own peak near 2.5 s (Codex); the longer gaps belong to screens that
/// carry a `Working` footer the rules classify directly. 5 s is about twice
/// that peak, so a quiet stretch inside a turn does not close it while the
/// return to the screen after an interrupt no report announces stays short.
/// Time the screen waits on the user is not silence and is not counted (see
/// [`TURN_REPORT_STALE`]).
pub const TURN_ACTIVE_QUIET: Duration = Duration::from_secs(5);

/// How long a `Running` turn may stay open with no report at all, however
/// much output keeps arriving. Every CLI with hooks reports during a turn (at
/// least a tool call, or the end), so a turn this old whose closing report
/// never came is one a periodic redraw is holding open; an approval report is
/// not subject to it because it waits for the user. The time without a report
/// counts only while the screen does not wait on the user: a screen the rules
/// read as `waiting_approval`, or as an `unknown` the definition declares,
/// stops this clock and [`TURN_ACTIVE_QUIET`]'s until it gives way.
pub const TURN_REPORT_STALE: Duration = Duration::from_secs(120);

/// How long after a screen rule first confirms `Running` a window whose CLI
/// should report its turns, and has sent no report since it started, is
/// marked. The first report of a turn is sent when the prompt is submitted,
/// so a window still without one this long after its screen first showed a
/// running turn means the hooks are not firing. The wait is measured from
/// that first confirmation, whether or not the screen is still running when
/// it ends; a turn a report opened never starts it. A taken-back window's
/// inherited turn does not start it either (see [`ReportsExpected`]).
pub const REPORT_GAP_GRACE: Duration = Duration::from_secs(10);

/// Where a window whose CLI reports its turns came from, which decides whether
/// the turn it is in when the engine starts is one the engine saw begin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportsExpected {
    /// A window the daemon launched: its first turn begins after the engine.
    FromLaunch,
    /// A window a restarted daemon took back. The previous daemon was told
    /// when the turn in progress began, and the new engine has no fact that
    /// says when it ends, so [`REPORT_GAP_GRACE`] is not measured until that
    /// turn is presumed over (see [`DetectionEngine::expect_status_reports`]).
    FromTakeBack,
}

/// The presumption that the turn a taken-back window was in is still running.
/// Held only while it may be; the engine drops it once the turn can be taken
/// as over.
#[derive(Debug, Clone, Copy)]
struct InheritedTurn {
    /// Where the quiet time and [`TURN_REPORT_STALE`] are measured from: the
    /// declaration, on a clock stopped while the screen waits on the user.
    since: Instant,
}

/// The raw judgement, kept behind one writer so that every change of it,
/// whichever path makes it, ends a wait on the user the same way.
mod raw;

/// When a presumed turn is over: `quiet_at` ([`TURN_ACTIVE_QUIET`] after its
/// last output) or `stale_at` ([`TURN_REPORT_STALE`] after its last report),
/// whichever the presumption is measured by. Both are absent while the screen
/// waits on the user, whose time neither counts.
#[derive(Debug, Clone, Copy, Default)]
struct TurnLimits {
    quiet_at: Option<Instant>,
    stale_at: Option<Instant>,
}

impl TurnLimits {
    fn reached(self, now: Instant) -> bool {
        [self.quiet_at, self.stale_at]
            .into_iter()
            .flatten()
            .any(|at| now >= at)
    }
}

/// What the engine and its handle share about status reports: whether they
/// are expected, and whether their absence is currently marked. Atomics so the
/// daemon can read both without a round trip to the driver task.
#[derive(Debug, Default)]
struct ReportWatch {
    expected: AtomicBool,
    gap: AtomicBool,
}

/// What was typed into a window that waits on its user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Typed {
    Nothing,
    /// Keys, none of them the submit key: a choice by its number, or a move
    /// between the choices.
    Keys,
    Submitted,
}

/// The dialog a wait for approval shows, as the rules read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dialog {
    /// The rule that reads it says that it asks for a permission.
    pub permission: bool,
    /// When it was first read.
    pub since: Instant,
}

/// A wait on the user that a finished screen no longer showed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gone {
    /// When it was first seen gone.
    pub at: Instant,
    /// Whether what went is a dialog that asked for a permission.
    pub permission: bool,
}

/// What the screen tells of the confirmed wait on the user that its status
/// does not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WaitSeen {
    /// The dialog of the latest wait for approval, changed only once another
    /// kind of dialog has held for the debounce. Stays as it is after the
    /// wait, until the next one is confirmed.
    pub dialog: Dialog,
    /// The last wait first seen gone while it was still the confirmed status,
    /// after an answer was typed. The debounce may never confirm that the
    /// window left it, when the next question shows soon enough.
    pub gone: Option<Gone>,
}

/// Whether `status` is one a CLI asks its user something in.
fn asks_user(status: DetectedStatus) -> bool {
    matches!(
        status,
        DetectedStatus::WaitingApproval | DetectedStatus::WaitingInput
    )
}

/// Attribution state for output the terminal produces on its own, which must
/// not be counted as evidence of work: an input's own echo and a resize's own
/// redraw. Kept for every window, whatever its definition declares, because a
/// turn a report opened measures its recent output the same way.
#[derive(Debug, Clone, Copy)]
struct OutputAttribution {
    /// `DaemonConfig::input_echo_window_ms`.
    echo_window: Duration,
    /// `DaemonConfig::resize_redraw_window_ms`.
    resize_window: Duration,
    /// Instant of the most recent `InputEcho::EchoOnly` write, or `None` when
    /// disarmed. Starts disarmed: nothing has been written yet.
    last_input_at: Option<Instant>,
    /// Instant of the most recent `on_resize_started` call, or `None` when
    /// disarmed. Starts disarmed: no resize has been requested yet.
    last_resize_at: Option<Instant>,
}

impl OutputAttribution {
    /// Whether output arriving at `now` is close enough to a recent
    /// `EchoOnly` write, or a recent resize arm, to be attributed to it
    /// rather than counted as evidence of work. Attribution is by time
    /// proximity, never by comparing byte sequences, and every consumer
    /// shares this one predicate.
    fn attributes_output(&self, now: Instant) -> bool {
        close_in_time(self.last_input_at, self.echo_window, now)
            || close_in_time(self.last_resize_at, self.resize_window, now)
    }
}

/// The activity band's clock. `Some(..)` exactly when the definition opted
/// into both `[activity]` and `[quiescence]`; the band does not exist outside
/// that envelope.
#[derive(Debug, Clone, Copy)]
struct AttributionGate {
    /// Instant the activity band measures from -- the most recent output chunk
    /// that was *not* attributed to an echo or a resize redraw -- or `None`
    /// while the band is closed. Starts at the engine's construction instant
    /// so a window that has produced no output at all keeps the timeline it
    /// had before attribution existed.
    activity_output_at: Option<Instant>,
}

/// Shared time-proximity predicate behind [`OutputAttribution::attributes_output`]:
/// whether `at` is set and less than `window` before `now`.
fn close_in_time(at: Option<Instant>, window: Duration, now: Instant) -> bool {
    at.is_some_and(|at| now.saturating_duration_since(at) < window)
}

/// What one evaluation reads off the window's screen copy. Read from one copy,
/// so the cursor and the rule verdict describe the same screen.
#[derive(Debug)]
struct ScreenReading {
    /// The model was replaced, a read of the copy was lost, or a copy was
    /// refused since the engine last read it, so the screen it judged before
    /// is gone.
    rebuilt: bool,
    counts: CopyCounts,
    cursor_hidden: bool,
    /// What the definition's rules say about this screen.
    rule: Option<WindowStatus>,
    /// That rule says that the dialog asks for a permission.
    permission: bool,
    /// The bottom rows show the definition's `turn_end_key.shown`.
    shows_turn_end_key: bool,
}

/// The rows a reading's rules are matched against, composer body taken out.
#[derive(Debug)]
struct RuleLines {
    /// The `region = "bottom"` window.
    bottom: Vec<String>,
    /// Every row, kept only when some rule reads `region = "screen"`.
    screen: Option<Vec<String>>,
}

/// Synchronous state machine turning PTY output, child-exit facts and
/// structured-source events into a confirmed [`WindowStatus`].
///
/// Every mutating method returns `Some(status)` exactly when the *confirmed*
/// status changed, and `None` otherwise; that return value is the only event
/// source behind `DaemonMessage::StatusChanged`.
#[derive(Debug)]
pub struct DetectionEngine {
    definition: Option<Definition>,
    copy: SharedCopy,
    /// The copy's counts as of the latest reading.
    counts: CopyCounts,
    /// Test seam; see [`DetectionEngine::poison_reading_after_calls`].
    #[cfg(feature = "fault-injection")]
    poison: PoisonCountdown,
    /// What the latest hook report says about the current turn.
    turn: TurnReport,
    /// The most recent output that was not an echo or a resize redraw; an open
    /// turn is over once it is [`TURN_ACTIVE_QUIET`] old.
    turn_output_at: Instant,
    /// When the latest report arrived; a `Running` turn is over once it is
    /// [`TURN_REPORT_STALE`] old.
    turn_report_at: Instant,
    /// Whether the rules have read an approval dialog since the latest
    /// report; only a dialog seen can be seen to give way.
    approval_dialog_seen: bool,
    attribution: OutputAttribution,
    /// The line being typed on in a window at rest, with the screen around it.
    /// Two when the screen differed at the latest key from the one typed on
    /// before: that may have been a paint half done, so the earlier one stays.
    /// Kept only where output is activity evidence.
    typed_on: Vec<InputLine>,
    confirm: Duration,
    bottom_line_count: usize,
    confirmed: DetectedStatus,
    /// Written only through [`DetectionEngine::set_raw`].
    raw: raw::Raw,
    last_output_at: Instant,
    attribution_gate: Option<AttributionGate>,
    exited: bool,
    /// Whether the screen model still reflects what the child drew. Cleared
    /// for as long as a screen loss stands, so screen-derived readings can
    /// tell "the screen is gone" apart from "the definition matched nothing".
    screen_trusted: bool,
    /// When an evaluation was first held back because the screen was still
    /// being drawn; `None` while nothing is held back.
    held_since: Option<Instant>,
    report_watch: Arc<ReportWatch>,
    /// What was typed since the wait on the user that is confirmed was first
    /// seen; `None` while no such wait shows.
    question_typed: Option<Typed>,
    /// The dialog the last finished screen showed; `None` when no rule read a
    /// wait for approval on it.
    dialog_read: Option<Dialog>,
    wait_seen: WaitSeen,
    /// Whether any status report has reached this engine.
    reports_seen: bool,
    /// When a rule of the screen first confirmed `Running`; a turn a report
    /// opened does not count, nor does one confirmed while `inherited_turn` is
    /// held.
    first_screen_running_at: Option<Instant>,
    /// The turn a taken-back window was in, while it may still be running.
    /// Never read by a judgement: it only holds back `first_screen_running_at`.
    inherited_turn: Option<InheritedTurn>,
    /// Whether the screen has shown `turn_end_key.shown` since the last
    /// submission. Every command that changes the CLI's version is submitted,
    /// so a submission clears it.
    turn_end_key_seen: bool,
    /// Whether something was submitted since the latest closing report: a
    /// turn may be starting that no report has opened yet.
    submitted: bool,
    /// Set when a press of the turn-end key closed the turn: until the next
    /// turn starts, a report does not reopen it (see
    /// [`DetectionEngine::on_press`]).
    press_hold: bool,
}

/// How long output must pause, with the cursor still hidden, before the
/// screen counts as finished: CLIs hide the cursor while they paint and show
/// it again at the end, so a hidden cursor that stays put this long belongs
/// to a screen the user is actually looking at.
pub const SETTLE_QUIET: Duration = Duration::from_millis(50);

/// The longest a judgement is held back for a screen that never finishes, so
/// output that keeps the cursor hidden is still judged.
pub const SETTLE_CEILING: Duration = Duration::from_millis(250);

/// The countdown behind [`DetectionEngine::poison_reading_after_calls`]:
/// `0` is disarmed, `n` panics the read after `n - 1` more. Atomic because a
/// reading takes the engine by shared reference.
#[cfg(feature = "fault-injection")]
#[derive(Debug, Default)]
struct PoisonCountdown(std::sync::atomic::AtomicUsize);

#[cfg(feature = "fault-injection")]
impl PoisonCountdown {
    fn arm(&self, calls: usize) {
        self.0.store(calls.saturating_add(1), Ordering::SeqCst);
    }

    /// Counts one read; `true` when it is this read's turn to panic.
    fn is_due(&self) -> bool {
        match self.0.load(Ordering::SeqCst) {
            0 => false,
            1 => {
                self.0.store(0, Ordering::SeqCst);
                true
            }
            left => {
                self.0.store(left - 1, Ordering::SeqCst);
                false
            }
        }
    }
}

/// The seam's failure, kept in its own item so the one `panic!` is reached
/// only through an armed seam.
#[cfg(feature = "fault-injection")]
#[allow(clippy::panic)] // the seam exists to make the read panic
fn fire_poison_seam() {
    panic!("poison seam: simulated read panic");
}

impl DetectionEngine {
    /// Builds an engine that judges `copy`, the copy of the window's screen
    /// its holder sends, so it reads the very screen the window shows.
    /// Whoever applies the copies reports each arrival with
    /// [`DetectionEngine::on_output`].
    ///
    /// The copy's counts as it stands are the engine's starting point: a
    /// model rebuilt before the engine existed is not a loss to it.
    ///
    /// The engine's readings wait on the copy's lock, so async code drives it
    /// only through [`DetectorHandle`], which runs it on blocking threads.
    ///
    /// `definition == None` means no usable definition was loaded: the engine
    /// then stays `Unknown` for its whole life instead of failing, keeping the
    /// daemon usable without detection.
    ///
    /// Values the definition leaves open (`confirm_ms`, `bottom_line_count`)
    /// are substituted from `config` here, since the definition loader applies
    /// no defaults of its own.
    #[must_use]
    pub fn new(definition: Option<Definition>, config: &DaemonConfig, copy: SharedCopy) -> Self {
        let confirm_ms = definition
            .as_ref()
            .and_then(|definition| definition.debounce)
            .map_or(config.confirm_ms, |debounce| debounce.confirm_ms);
        let bottom_line_count = definition
            .as_ref()
            .and_then(|definition| definition.bottom_line_count)
            .unwrap_or(config.bottom_line_count);

        let mut definition = definition;
        if let Some(definition) = definition.as_mut() {
            // Highest priority first, so arbitration is a plain scan and ties
            // keep declaration order (stable sort).
            definition.rules.sort_by_key(|rule| Reverse(rule.priority));
        }

        let now = Instant::now();
        // Attribution exists only for definitions that opted into both
        // time-based judgements, so suppressing activity evidence can at most
        // move an evaluation into the hold region, never create a new status.
        let attribution_gate = definition.as_ref().and_then(|definition| {
            (definition.activity.is_some() && definition.quiescence.is_some()).then_some(
                AttributionGate {
                    activity_output_at: Some(now),
                },
            )
        });
        // The initial reason reflects only whether a definition
        // was loaded, never a time-derived judgement -- a definition with an
        // activity-only table would otherwise report a working status before
        // a single byte of output has arrived.
        let initial = match definition.as_ref() {
            Some(_) => DetectedStatus::Unknown(UnknownReason::NotYetJudged),
            None => DetectedStatus::Unknown(UnknownReason::NoDefinition),
        };
        let counts = copy.counts();
        Self {
            definition,
            copy,
            counts,
            #[cfg(feature = "fault-injection")]
            poison: PoisonCountdown::default(),
            turn: TurnReport::Unreported,
            turn_output_at: now,
            turn_report_at: now,
            approval_dialog_seen: false,
            attribution: OutputAttribution {
                echo_window: Duration::from_millis(config.input_echo_window_ms),
                resize_window: Duration::from_millis(config.resize_redraw_window_ms),
                last_input_at: None,
                last_resize_at: None,
            },
            typed_on: Vec::new(),
            confirm: Duration::from_millis(confirm_ms),
            bottom_line_count: usize::from(bottom_line_count),
            confirmed: initial,
            raw: raw::Raw::new(initial, now),
            last_output_at: now,
            attribution_gate,
            exited: false,
            screen_trusted: true,
            held_since: None,
            report_watch: Arc::new(ReportWatch::default()),
            question_typed: None,
            dialog_read: None,
            wait_seen: WaitSeen {
                dialog: Dialog {
                    permission: false,
                    since: now,
                },
                gone: None,
            },
            reports_seen: false,
            first_screen_running_at: None,
            inherited_turn: None,
            turn_end_key_seen: false,
            submitted: false,
            press_hold: false,
        }
    }

    /// Declares that this window's CLI is expected to report its turns. A
    /// window whose screen shows a running turn for [`REPORT_GAP_GRACE`] with
    /// no report is marked (see [`DetectionEngine::report_gap`]). For a
    /// taken-back window the wait is measured from the first running turn after
    /// the one it was in has closed: no output for [`TURN_ACTIVE_QUIET`], or
    /// [`TURN_REPORT_STALE`], neither counting while the screen waits on the
    /// user. Never changes the confirmed status.
    pub fn expect_status_reports(&mut self, origin: ReportsExpected) {
        self.report_watch.expected.store(true, Ordering::SeqCst);
        if origin == ReportsExpected::FromTakeBack {
            // A start recorded before this declaration belongs to nothing the
            // window has shown since it was taken back.
            self.first_screen_running_at = None;
            self.inherited_turn = Some(InheritedTurn {
                since: Instant::now(),
            });
        }
    }

    /// Whether reports are expected, were never received, and the screen has
    /// shown a running turn for [`REPORT_GAP_GRACE`] (a taken-back window's
    /// inherited turn excluded; see [`DetectionEngine::expect_status_reports`]).
    /// A report clears the mark for good.
    #[must_use]
    pub fn report_gap(&self) -> bool {
        self.report_gap_at(Instant::now())
    }

    fn report_gap_at(&self, now: Instant) -> bool {
        self.report_watch.expected.load(Ordering::SeqCst)
            && !self.reports_seen
            && self
                .report_gap_deadline()
                .is_some_and(|deadline| now >= deadline)
    }

    fn report_gap_deadline(&self) -> Option<Instant> {
        self.first_screen_running_at
            .and_then(|at| at.checked_add(REPORT_GAP_GRACE))
    }

    /// Publishes the mark to the handle, warning once when it is raised. The
    /// mark can only rise once: a report ends the condition for good.
    fn publish_report_gap(&mut self) {
        let gap = self.report_gap();
        let was = self.report_watch.gap.swap(gap, Ordering::SeqCst);
        if gap && !was {
            tracing::warn!(
                definition = self
                    .definition
                    .as_ref()
                    .map_or("", |definition| definition.name.as_str()),
                "the screen shows a running turn but no status report has arrived; the CLI's hooks may not be firing"
            );
        }
    }

    /// Records that output has reached the model, and re-evaluates the
    /// screen as the model now shows it. One call may stand for any number
    /// of chunks: the model holds all of them.
    ///
    /// The arrival instant is what the opt-in time-based judgements measure
    /// their elapsed time from -- except that output attributed to an
    /// input's echo or a resize's own redraw leaves the activity band's own
    /// clock untouched, since neither a terminal echoing a keystroke -- in time,
    /// or late but on the line being typed alone -- nor a
    /// redraw following a terminal resize is evidence of work. Rule matching
    /// reads the screen either way.
    ///
    /// A model that was rebuilt, or a read of the copy that was lost, since
    /// the last reading (see [`CopyRead`](crate::detector::CopyRead)) is
    /// evidence of nothing: the call degrades instead of evaluating (see
    /// [`DetectionEngine::degrade_after_screen_loss`]), leaving both the
    /// quiescence clock and the attribution timeline where they were.
    ///
    /// Rules are matched only against a finished screen (see
    /// [`DetectionEngine::screen_finished`]); output that ends mid-paint is
    /// judged once the paint finishes, which
    /// [`DetectionEngine::next_deadline`] schedules.
    pub fn on_output(&mut self) -> Option<DetectedStatus> {
        let now = Instant::now();
        // Before this arrival refreshes the clock: a turn already silent for
        // the quiet time stays closed however soon output resumes.
        self.close_quiet_turn(now);
        let reading = self.read_screen();
        if reading.rebuilt {
            return self.degrade_after_screen_loss(&reading);
        }
        self.last_output_at = now;
        if self.shows_typing_alone() {
            self.withdraw_activity(now, reading.rule);
        } else if !self.attribution.attributes_output(now) {
            self.turn_output_at = now;
            if let Some(gate) = self.attribution_gate.as_mut() {
                gate.activity_output_at = Some(now);
            }
        }
        self.evaluate(now, &reading)
    }

    /// Records that input was written to the PTY, before the write itself.
    ///
    /// Only a definition that opted into *both* time-based judgements has an
    /// activity band to close; every window still attributes the echo. Typing
    /// never closes an open turn; a press of the definition's turn-end key is
    /// [`DetectionEngine::on_press`]'s. A [`InputEcho::MayStartWork`] here is
    /// a submission (or the daemon moving the CLI on): it ends a press's hold
    /// and counts as the start of a turn. Never changes the confirmed status,
    /// so it returns nothing.
    pub fn on_input(&mut self, echo: InputEcho) {
        self.attribute_input(echo);
        self.note_typed(match echo {
            InputEcho::EchoOnly => Typed::Keys,
            InputEcho::MayStartWork => Typed::Submitted,
        });
        if echo == InputEcho::MayStartWork {
            self.note_submission();
        }
    }

    /// Records that an interrupt was written to the PTY, before the write
    /// itself: attributed as [`DetectionEngine::on_input`] does, but it starts
    /// no turn, so it neither releases a press's hold, counts as a submission
    /// nor clears what the screen has shown of the turn-end key. Never changes
    /// the confirmed status, so it returns nothing.
    pub fn on_interrupt_input(&mut self, echo: InputEcho) {
        self.attribute_input(echo);
    }

    /// Records that the definition's turn-end key was pressed, after the
    /// write's input notification and before the write itself.
    ///
    /// Closes the open turn -- one a report opened, a taken-back window's
    /// inherited one, or one a submission since the latest closing report may
    /// have started -- when `press` is the definition's `[turn_end_key]` and
    /// the screen has shown its `shown` since the last submission, and then
    /// holds it closed: until a submission, the daemon moving the CLI on, the
    /// screen confirming `Running` or a closing report, a report does not
    /// reopen it. A press is not a report. Evaluates at once when it closed
    /// something; returns `None` otherwise.
    pub fn on_press(&mut self, press: NamedPress) -> Option<DetectedStatus> {
        let declared = self.turn_end_key().map(|turn_end_key| turn_end_key.key);
        if declared != Some(press) || !self.turn_end_key_seen {
            return None;
        }
        let open = matches!(
            self.turn,
            TurnReport::Running | TurnReport::AwaitingApproval
        ) || self.inherited_turn.is_some()
            || self.submitted;
        if !open {
            return None;
        }
        self.turn = TurnReport::Closed;
        self.approval_dialog_seen = false;
        self.inherited_turn = None;
        self.submitted = false;
        self.press_hold = true;
        tracing::debug!(key = ?press, "detector press hold set");
        self.read_and_evaluate(Instant::now())
    }

    /// The attribution an input write arms or disarms.
    fn attribute_input(&mut self, echo: InputEcho) {
        match echo {
            // A human editing a line is direct evidence the window is not
            // working, so the band closes at once rather than waiting out a
            // boundary an earlier real output left open.
            InputEcho::EchoOnly => {
                self.attribution.last_input_at = Some(Instant::now());
                if let Some(gate) = self.attribution_gate.as_mut() {
                    gate.activity_output_at = None;
                    self.note_typed_line();
                }
            }
            // Disarms both attribution sources, so a submitted line's own
            // output counts as activity right away even if it follows closely
            // on an armed resize.
            InputEcho::MayStartWork => {
                self.attribution.last_input_at = None;
                self.attribution.last_resize_at = None;
                self.typed_on.clear();
            }
        }
    }

    /// Remembers the line being typed on, if the window is at rest. The screen
    /// of the first key is kept for as long as nothing else changes, so the
    /// prompt is known without what was typed.
    fn note_typed_line(&mut self) {
        let mut typed_on = std::mem::take(&mut self.typed_on);
        if self.confirmed != DetectedStatus::Idle {
            return;
        }
        self.typed_on = self
            .copy
            .read(|copy| {
                if let Some(same) = typed_on
                    .iter()
                    .position(|line| line.is_all_that_changed(copy))
                {
                    vec![typed_on.swap_remove(same)]
                } else {
                    typed_on.truncate(1);
                    typed_on.extend(InputLine::of(copy));
                    typed_on
                }
            })
            .value
            .unwrap_or_default();
    }

    /// Whether the screen of a window at rest differs from the one that was
    /// typed on in nothing but the line being typed. The output is then the
    /// echo however late it comes: over a slow connection, or on a busy
    /// machine.
    fn shows_typing_alone(&mut self) -> bool {
        if self.confirmed != DetectedStatus::Idle {
            self.typed_on.clear();
        }
        !self.typed_on.is_empty()
            && self
                .copy
                .read(|copy| {
                    self.typed_on
                        .iter()
                        .any(|line| line.is_all_that_changed(copy))
                })
                .value
                .unwrap_or(false)
    }

    /// Closes the activity band, and drops the judgement it led to where
    /// nothing else speaks for one. A shell draws an echo in steps, and one of
    /// them can look like more than that.
    fn withdraw_activity(&mut self, now: Instant, rule: Option<WindowStatus>) {
        if let Some(gate) = self.attribution_gate.as_mut() {
            gate.activity_output_at = None;
        }
        let activity = self
            .definition
            .as_ref()
            .and_then(|definition| definition.activity)
            .map(|activity| declare_status(activity.status));
        if activity == Some(self.raw.status())
            && matches!(self.judge(now, rule), RawJudgement::Hold)
        {
            self.set_raw(self.confirmed, now, now);
        }
    }

    /// The one place a turn may start: records the submission, clears the
    /// turn-end key's sighting and ends a press's hold.
    fn note_submission(&mut self) {
        self.release_press_hold("submission");
        self.submitted = true;
        if self.turn_end_key_seen {
            self.turn_end_key_seen = false;
            tracing::debug!("detector turn-end key cleared by a submission");
        }
    }

    /// Ends a press's hold; `fact` names what ended it, for the log.
    fn release_press_hold(&mut self, fact: &'static str) {
        if self.press_hold {
            self.press_hold = false;
            tracing::debug!(fact, "detector press hold released");
        }
    }

    /// Records that a PTY resize was requested, before the resize itself runs
    /// and before the redrawn output it produces arrives.
    ///
    /// Unlike `InputEcho::EchoOnly`, arming a resize never touches the
    /// activity band itself, so a window already mid-work keeps its `Running`
    /// status across a resize. The output chunk that arrives less than
    /// `resize_redraw_window_ms` after this call is not counted as activity
    /// evidence, but it still reaches the virtual screen so rule matching is
    /// unaffected. Calling this again before the previous window elapses
    /// re-arms it, with no upper bound. Never changes the confirmed status,
    /// so it returns nothing.
    pub fn on_resize_started(&mut self) {
        self.attribution.last_resize_at = Some(Instant::now());
    }

    /// Re-evaluates at the current instant, without any new evidence.
    ///
    /// The driver calls this once a deadline returned by
    /// [`DetectionEngine::next_deadline`] expires.
    pub fn on_tick(&mut self) -> Option<DetectedStatus> {
        self.read_and_evaluate(Instant::now())
    }

    /// Records that the model was resized. The size itself is the model's;
    /// this only checks that the model survived the resize, and degrades at
    /// once when it had to be rebuilt (see
    /// [`DetectionEngine::degrade_after_screen_loss`]). Returns `None` for
    /// every ordinary resize.
    pub fn on_resized(&mut self) -> Option<DetectedStatus> {
        let reading = self.read_screen();
        if reading.rebuilt {
            return self.degrade_after_screen_loss(&reading);
        }
        None
    }

    /// The degradation behind a screen the model had to rebuild or a read of
    /// it that was lost, noticed by any reading through a changed
    /// [`CopyRead`](crate::detector::CopyRead) count.
    ///
    /// Confirms `Unknown(ScreenLost)` at once, without waiting out
    /// `confirm_ms` and regardless of what the raw judgement would otherwise
    /// say, rather than letting a status the evidence no
    /// longer supports keep accumulating hold time. `Exited` outranks it, and
    /// structured-source events survive it. Neither the quiescence clock
    /// (`last_output_at`) nor the attribution timeline moves here: the event
    /// destroyed evidence, it did not produce any.
    fn degrade_after_screen_loss(&mut self, reading: &ScreenReading) -> Option<DetectedStatus> {
        self.screen_trusted = false;
        self.held_since = None;
        if self.exited {
            return None;
        }
        let unknown = DetectedStatus::Unknown(UnknownReason::ScreenLost);
        let now = Instant::now();
        self.set_raw(unknown, now, now);
        self.confirm_now(unknown, reading.rule)
    }

    /// Handles the child-exit notification: `Exited` is a mechanical fact, so
    /// it is confirmed immediately (a debounce-exempt transition) and outranks
    /// every later judgement for the rest of the engine's life.
    pub fn on_exit(&mut self) -> Option<DetectedStatus> {
        self.exited = true;
        let now = Instant::now();
        self.set_raw(DetectedStatus::Exited, now, now);
        self.confirm_now(DetectedStatus::Exited, None)
    }

    /// Makes `status` the raw judgement. Every path that changes it comes
    /// here, so a wait on the user it ends stops the turn clocks however it
    /// ends (see [`raw::Raw::replace`]).
    fn set_raw(&mut self, status: DetectedStatus, now: Instant, evidence_at: Instant) {
        self.raw.replace(
            status,
            now,
            evidence_at,
            raw::TurnClocks {
                output_at: &mut self.turn_output_at,
                report_at: &mut self.turn_report_at,
                inherited_since: self.inherited_turn.as_mut().map(|turn| &mut turn.since),
            },
        );
    }

    /// Records a structured-source report and re-evaluates.
    ///
    /// A report says where a turn began or ended (see [`TurnReport`]) and has
    /// no expiry; it does not override the screen, only fills in what the
    /// screen cannot show. The transition it causes is debounced like any
    /// other. While a press holds the turn closed (see
    /// [`DetectionEngine::on_press`]), a report that would open one leaves it
    /// closed; a closing report ends the hold.
    pub fn on_status_event(&mut self, status: WindowStatus) -> Option<DetectedStatus> {
        let now = Instant::now();
        self.reports_seen = true;
        self.inherited_turn = None;
        let reported = TurnReport::after_report(status);
        if reported == TurnReport::Closed {
            self.submitted = false;
            self.release_press_hold("closing_report");
        }
        if self.press_hold && matches!(reported, TurnReport::Running | TurnReport::AwaitingApproval)
        {
            tracing::debug!(
                report = ?status,
                "detector report dropped while a press holds the turn closed"
            );
        } else {
            self.turn = reported;
        }
        self.turn_report_at = now;
        self.approval_dialog_seen = false;
        // A turn opened after a silence longer than the quiet time would be
        // over before it began, so its clock restarts at the report.
        if self.turn.closes_on_silence()
            && now.saturating_duration_since(self.turn_output_at) >= TURN_ACTIVE_QUIET
        {
            self.turn_output_at = now;
        }
        self.read_and_evaluate(now)
    }

    /// Makes the engine's read of the copy panic once `calls` more reads
    /// have run, inside the read's containment, so that read is lost. A test
    /// seam (the `fault-injection` feature only).
    #[cfg(feature = "fault-injection")]
    pub fn poison_reading_after_calls(&mut self, calls: usize) {
        self.poison.arm(calls);
    }

    /// Returns the confirmed status, projected to [`WindowStatus`] (see
    /// [`DetectionEngine::detected`] for the reason behind an `Unknown`).
    #[must_use]
    pub fn status(&self) -> WindowStatus {
        self.confirmed.status()
    }

    /// Returns the confirmed status together with why it is `Unknown`, when
    /// it is.
    #[must_use]
    pub fn detected(&self) -> DetectedStatus {
        self.confirmed
    }

    /// Reads the copy once (see [`ScreenReading`]), without recording what
    /// was read.
    fn take_reading(&self) -> ScreenReading {
        let composer = self
            .definition
            .as_ref()
            .and_then(|definition| definition.composer.as_ref());
        let has_rules = self
            .definition
            .as_ref()
            .is_some_and(|definition| !definition.rules.is_empty());
        let reads_screen = self.definition.as_ref().is_some_and(|definition| {
            definition
                .rules
                .iter()
                .any(|rule| rule.region == Region::Screen)
        });
        #[cfg(feature = "fault-injection")]
        let poisoned = self.poison.is_due();
        let read = self.copy.read(|copy| {
            #[cfg(feature = "fault-injection")]
            if poisoned {
                fire_poison_seam();
            }
            let lines = has_rules.then(|| {
                let all = match composer {
                    Some(section) => reading::lines_without_composer(copy, section),
                    None => reading::all_lines(copy),
                };
                if reads_screen {
                    RuleLines {
                        bottom: reading::bottom_window(copy, &all, self.bottom_line_count),
                        screen: Some(all),
                    }
                } else {
                    RuleLines {
                        bottom: reading::window_of(copy, all, self.bottom_line_count),
                        screen: None,
                    }
                }
            });
            (copy.cursor_hidden, lines)
        });
        let counts = CopyCounts {
            generation: read.generation,
            read_losses: read.read_losses,
            refused: read.refused,
        };
        let (cursor_hidden, lines) = read.value.unwrap_or_default();
        let shows_turn_end_key = lines
            .as_ref()
            .is_some_and(|lines| self.shows_turn_end_key(&lines.bottom));
        // Matched after the copy is read, so the reader does not hold it
        // through the regular expressions.
        let rule = lines.and_then(|lines| self.match_rules(&lines));
        ScreenReading {
            shows_turn_end_key,
            rebuilt: counts != self.counts,
            counts,
            cursor_hidden,
            rule: rule.map(|rule| rule.status),
            permission: rule.is_some_and(|rule| rule.permission),
        }
    }

    /// Reads the copy once and remembers its generation and lost reads, so
    /// the next reading only reports a loss that happened after this one.
    fn read_screen(&mut self) -> ScreenReading {
        let reading = self.take_reading();
        self.counts = reading.counts;
        if reading.shows_turn_end_key && !self.turn_end_key_seen {
            self.turn_end_key_seen = true;
            tracing::debug!("detector turn-end key shown since the last submission");
        }
        reading
    }

    /// Whether `bottom` shows the definition's `turn_end_key.shown`.
    fn shows_turn_end_key(&self, bottom: &[String]) -> bool {
        self.turn_end_key()
            .is_some_and(|turn_end_key| bottom.iter().any(|line| turn_end_key.shown.is_match(line)))
    }

    /// The definition's `[turn_end_key]`, if it declares one.
    fn turn_end_key(&self) -> Option<&TurnEndKey> {
        self.definition
            .as_ref()
            .and_then(|definition| definition.turn_end_key.as_ref())
    }

    /// Reads the model once and evaluates that screen, or degrades when the
    /// model was rebuilt since the last reading.
    fn read_and_evaluate(&mut self, now: Instant) -> Option<DetectedStatus> {
        let reading = self.read_screen();
        if reading.rebuilt {
            return self.degrade_after_screen_loss(&reading);
        }
        self.evaluate(now, &reading)
    }

    /// Returns the earliest instant at which [`DetectionEngine::on_tick`]
    /// could change something -- a pending debounce, a `window_ms` / `after_ms`
    /// boundary or the end of an open turn's quiet time -- or `None` when nothing is
    /// scheduled.
    #[must_use]
    pub fn next_deadline(&self) -> Option<Instant> {
        if self.exited {
            return None;
        }

        let now = Instant::now();
        let mut earliest: Option<Instant> = None;

        if self.raw.status() != self.confirmed {
            earliest = min_deadline(earliest, self.raw.since().checked_add(self.confirm));
        }
        if let Some(dialog) = self.other_dialog() {
            earliest = min_deadline(earliest, dialog.since.checked_add(self.confirm));
        }
        if let Some(held_since) = self.held_since {
            earliest = min_deadline(
                earliest,
                min_deadline(
                    self.last_output_at.checked_add(SETTLE_QUIET),
                    held_since.checked_add(SETTLE_CEILING),
                ),
            );
        }
        if let Some(definition) = self.definition.as_ref() {
            if let Some(activity) = definition.activity {
                // A closed activity band contributes no wakeup, but the other terms
                // must survive that: `?` here would return from `next_deadline` and
                // leave the driver sleeping forever on `wait_until(None)`.
                earliest = min_deadline(
                    earliest,
                    self.activity_output_at()
                        .and_then(|at| boundary(at, activity.window_ms))
                        .filter(|deadline| *deadline > now),
                );
            }
            if let Some(quiescence) = definition.quiescence {
                earliest = min_deadline(
                    earliest,
                    boundary(self.last_output_at, quiescence.after_ms)
                        .filter(|deadline| *deadline > now),
                );
            }
        }
        // The inherited turn schedules nothing: no judgement reads it, and the
        // evaluation that could record a running screen closes it first.
        let turn = self.report_turn_limits();
        for limit in [turn.quiet_at, turn.stale_at] {
            earliest = min_deadline(earliest, limit.filter(|deadline| *deadline > now));
        }
        if self.report_watch.expected.load(Ordering::SeqCst) && !self.reports_seen {
            earliest = min_deadline(
                earliest,
                self.report_gap_deadline()
                    .filter(|deadline| *deadline > now),
            );
        }

        earliest
    }

    /// The instant the activity band measures from, or `None` when the band is
    /// closed. Falls back to `last_output_at` when no gate exists.
    ///
    /// `None` means the activity table contributes nothing at this instant --
    /// neither a judgement nor a deadline. Callers must treat it as one absent
    /// term among several, not as an absent result.
    fn activity_output_at(&self) -> Option<Instant> {
        match self.attribution_gate {
            Some(gate) => gate.activity_output_at,
            None => Some(self.last_output_at),
        }
    }

    /// A judgement read off the screen is made only on a finished screen and
    /// dated from when that screen started to be drawn, so a paint begun
    /// before a write never counts as a reaction to it. An open turn with
    /// recent output reads no screen and is judged at once. A judgement made
    /// earlier still matures through the debounce while the next paint is
    /// under way.
    fn evaluate(&mut self, now: Instant, reading: &ScreenReading) -> Option<DetectedStatus> {
        self.close_quiet_turn(now);
        let judged = if self.screen_finished(now, reading.cursor_hidden) {
            let evidence_at = self.held_since.unwrap_or(now);
            self.held_since = None;
            self.settle_answered_approval(now, reading.rule);
            self.note_dialog(now, reading);
            let judged = self.judge(now, reading.rule);
            if let RawJudgement::Status(status) = judged {
                self.note_question(now, status, reading.rule);
            }
            Some((judged, evidence_at))
        } else {
            self.held_since.get_or_insert(now);
            self.running_turn_status()
                .map(|status| (RawJudgement::Status(status), now))
        };
        if let Some((RawJudgement::Status(raw), evidence_at)) = judged
            && raw != self.raw.status()
        {
            self.set_raw(raw, now, evidence_at);
        }

        if self.raw.status() != self.confirmed
            && now.saturating_duration_since(self.raw.since()) >= self.confirm
        {
            return self.confirm_now(self.raw.status(), reading.rule);
        }
        if let Some(dialog) = self.other_dialog()
            && now.saturating_duration_since(dialog.since) >= self.confirm
        {
            self.wait_seen.dialog = dialog;
        }
        None
    }

    /// Notes which dialog a finished screen shows. One that gives way for a
    /// moment, to anything, is counted anew.
    fn note_dialog(&mut self, now: Instant, reading: &ScreenReading) {
        let permission =
            (reading.rule == Some(WindowStatus::WaitingApproval)).then_some(reading.permission);
        if self.dialog_read.map(|dialog| dialog.permission) != permission {
            self.dialog_read = permission.map(|permission| Dialog {
                permission,
                since: now,
            });
        }
    }

    /// The dialog that shows in the confirmed wait for approval when it is of
    /// another kind than the one that wait is known by.
    fn other_dialog(&self) -> Option<Dialog> {
        self.dialog_read.filter(|dialog| {
            self.confirmed == DetectedStatus::WaitingApproval
                && dialog.permission != self.wait_seen.dialog.permission
        })
    }

    /// Notes whether a finished screen, judged `status`, still shows the wait
    /// on the user that is confirmed.
    ///
    /// A screen counts as finished when its cursor shows or its output pauses,
    /// so a part of a redraw can be read as one, and this does not wait out
    /// the debounce that absorbs it. The wait is therefore only taken as over
    /// after something was typed, which no redraw does by itself, and when a
    /// rule reads another status, or no rule reads any after the answer was
    /// submitted. An answer given in any other way ends with the status.
    fn note_question(&mut self, now: Instant, status: DetectedStatus, rule: Option<WindowStatus>) {
        if status == self.confirmed {
            if asks_user(status) {
                self.question_typed.get_or_insert(Typed::Nothing);
            }
            return;
        }
        let answered = match rule {
            // The report of another tool, not the screen, is what differs.
            Some(rule) if rule == self.confirmed.status() => return,
            Some(_) => Typed::Keys,
            None => Typed::Submitted,
        };
        if self.question_typed >= Some(answered) {
            self.question_typed = None;
            self.wait_seen.gone = Some(Gone {
                at: now,
                permission: self.wait_seen.dialog.permission,
            });
        }
    }

    /// Notes that `typed` was written while a question shows.
    fn note_typed(&mut self, typed: Typed) {
        self.question_typed = self.question_typed.map(|before| before.max(typed));
    }

    /// Ends a turn a `Running` report opened once no output has come for
    /// [`TURN_ACTIVE_QUIET`], or no report for [`TURN_REPORT_STALE`]. It stays
    /// closed -- later output does not reopen it -- until the next opening
    /// report (or, after a press closed it, until the hold ends: see
    /// [`DetectionEngine::on_press`]), so a redraw long after an interrupt no
    /// report announced cannot bring `Running` back. Ends a taken-back
    /// window's inherited turn by the same limits, so both are judged before
    /// new output moves the quiet time.
    fn close_quiet_turn(&mut self, now: Instant) {
        if self.report_turn_limits().reached(now) {
            self.turn = TurnReport::Closed;
        }
        self.close_inherited_turn(now);
    }

    /// Drops the presumption that a taken-back window's turn is still running
    /// once it can be taken as over, by the same limits as
    /// [`DetectionEngine::close_quiet_turn`].
    fn close_inherited_turn(&mut self, now: Instant) {
        let Some(inherited) = self.inherited_turn else {
            return;
        };
        let limits = self.turn_limits(
            Some(inherited.since.max(self.turn_output_at)),
            Some(inherited.since),
        );
        if limits.reached(now) {
            self.inherited_turn = None;
        }
    }

    /// The limits of the turn a report opened: the quiet time for a turn that
    /// closes on silence, the stale time for a `Running` one.
    fn report_turn_limits(&self) -> TurnLimits {
        self.turn_limits(
            self.turn.closes_on_silence().then_some(self.turn_output_at),
            (self.turn == TurnReport::Running).then_some(self.turn_report_at),
        )
    }

    /// The one rule both presumed turns close by; each caller passes where its
    /// quiet time and stale time run from, or `None` for a limit it is not
    /// measured by. Nothing closes while the screen waits on the user, and the
    /// clocks it stopped resume once it gives way (see [`raw::Raw::replace`]).
    fn turn_limits(&self, quiet_from: Option<Instant>, stale_from: Option<Instant>) -> TurnLimits {
        if self.raw.waits_on_user() {
            return TurnLimits::default();
        }
        TurnLimits {
            quiet_at: quiet_from.and_then(|from| from.checked_add(TURN_ACTIVE_QUIET)),
            stale_at: stale_from.and_then(|from| from.checked_add(TURN_REPORT_STALE)),
        }
    }

    /// Ends an approval the CLI need not report the answer to (Claude Code's
    /// next report is the tool's end): once the dialog has been read, a
    /// running screen in its place means it was granted and the tool's run
    /// is a running turn; a screen at rest means it was refused.
    fn settle_answered_approval(&mut self, now: Instant, rule: Option<WindowStatus>) {
        if self.turn != TurnReport::AwaitingApproval || !self.screen_trusted {
            return;
        }
        match rule {
            Some(WindowStatus::WaitingApproval) => self.approval_dialog_seen = true,
            Some(WindowStatus::Running) if self.approval_dialog_seen => {
                self.turn = TurnReport::Running;
                self.turn_output_at = now;
                self.turn_report_at = now;
            }
            Some(WindowStatus::WaitingInput | WindowStatus::Idle | WindowStatus::Interrupted)
                if self.approval_dialog_seen =>
            {
                self.turn = TurnReport::Closed;
            }
            _ => {}
        }
    }

    /// `Running` while a report-opened turn is in flight, without reading the
    /// screen. A lost screen is never rescued by a report.
    fn running_turn_status(&self) -> Option<DetectedStatus> {
        (self.screen_trusted && self.turn == TurnReport::Running).then_some(DetectedStatus::Running)
    }

    /// What an open turn adds to a screen the rules do not positively
    /// classify (`rule` is `None`, or `WaitingInput`). An approval report
    /// stands only over a screen that shows nothing the rules know; a screen
    /// that plainly waits for input is the state.
    fn open_turn_status(&self, rule: Option<WindowStatus>) -> Option<DetectedStatus> {
        if !self.screen_trusted {
            return None;
        }
        match self.turn {
            TurnReport::Running => Some(DetectedStatus::Running),
            TurnReport::AwaitingApproval if rule.is_none() => Some(DetectedStatus::WaitingApproval),
            _ => None,
        }
    }

    /// Whether the screen may be read now: the cursor is shown (the CLI
    /// finished its paint), or it stays hidden but output has paused for
    /// [`SETTLE_QUIET`], or reading has already been held back for
    /// [`SETTLE_CEILING`]. Always true once nothing screen-derived is judged
    /// any more (the child exited, or no definition was loaded).
    fn screen_finished(&self, now: Instant, cursor_hidden: bool) -> bool {
        self.exited
            || self.definition.is_none()
            || !cursor_hidden
            || now.saturating_duration_since(self.last_output_at) >= SETTLE_QUIET
            || self
                .held_since
                .is_some_and(|since| now.saturating_duration_since(since) >= SETTLE_CEILING)
    }

    /// The only place the confirmed status is assigned, so the screen-trust
    /// state has a single point to be restored from: confirming a status the
    /// window accepts input in ([`handoff::is_ready`]) means the child
    /// repainted its own prompt, which is what a trustworthy screen looks
    /// like after a loss. `screen_rule` is what the rules say about the
    /// screen the status is confirmed on.
    fn confirm_now(
        &mut self,
        status: DetectedStatus,
        screen_rule: Option<WindowStatus>,
    ) -> Option<DetectedStatus> {
        if self.confirmed == status {
            return None;
        }
        // The screen confirming a running turn while a press holds the turn
        // closed means the CLI went on: the hold ends, and for a window whose
        // CLI reports, the turn is open again. A window that never reported
        // stays judged by its screen alone.
        if self.press_hold
            && status == DetectedStatus::Running
            && screen_rule == Some(WindowStatus::Running)
        {
            self.release_press_hold("screen_running");
            if self.reports_seen {
                let now = Instant::now();
                self.turn = TurnReport::Running;
                self.turn_output_at = now;
                self.turn_report_at = now;
            }
        }
        self.confirmed = status;
        if status == DetectedStatus::WaitingApproval {
            // A wait only a report tells of shows no dialog a rule knows.
            let dialog = self.dialog_read.unwrap_or(Dialog {
                permission: false,
                since: Instant::now(),
            });
            if dialog.permission != self.wait_seen.dialog.permission {
                self.wait_seen.dialog = dialog;
            }
        }
        self.question_typed = asks_user(status).then_some(Typed::Nothing);
        if status == DetectedStatus::Running
            && self.first_screen_running_at.is_none()
            && self.inherited_turn.is_none()
            && screen_rule == Some(WindowStatus::Running)
        {
            self.first_screen_running_at = Some(Instant::now());
        }
        if handoff::is_ready(status.status()) {
            self.screen_trusted = true;
        }
        Some(status)
    }

    fn judge(&self, now: Instant, rule: Option<WindowStatus>) -> RawJudgement {
        if self.exited {
            return RawJudgement::Status(DetectedStatus::Exited);
        }
        let Some(definition) = self.definition.as_ref() else {
            return RawJudgement::Status(DetectedStatus::Unknown(UnknownReason::NoDefinition));
        };
        if let Some(status) = rule
            && status != WindowStatus::WaitingInput
        {
            return RawJudgement::Status(declare_status(status));
        }
        if let Some(status) = self.open_turn_status(rule) {
            return RawJudgement::Status(status);
        }
        if let Some(status) = rule {
            return RawJudgement::Status(declare_status(status));
        }
        self.judge_by_time(definition, now)
    }

    /// The highest-priority rule matching `lines`, the screen's rows with the
    /// composer's body taken out. Runs after the model's lock is released.
    fn match_rules(&self, lines: &RuleLines) -> Option<&Rule> {
        let definition = self.definition.as_ref()?;
        let bottom = &lines.bottom;
        let matched = definition.rules.iter().find(|rule| {
            let rows = match rule.region {
                Region::Bottom => bottom.as_slice(),
                Region::Screen => lines.screen.as_deref().unwrap_or_default(),
            };
            rows.iter().any(|line| rule.pattern.is_match(line))
        });
        // Diagnostic aid for definition authors: at debug level the daemon
        // logs what the engine matched against, so a pattern mismatch can be
        // diagnosed from the log alone.
        tracing::debug!(
            matched = ?matched.map(|rule| rule.status),
            lines = ?bottom,
            screen = ?lines.screen,
            "detector match window"
        );
        matched
    }

    /// Time-based judgements are opt-in per definition, and their semantics
    /// differ by configuration: only the two-sided configuration has a hold
    /// region, because holding in a one-sided one would keep a vanished
    /// `WaitingApproval` alive and defeat the fail-safe default.
    fn judge_by_time(&self, definition: &Definition, now: Instant) -> RawJudgement {
        let elapsed = now.saturating_duration_since(self.last_output_at);
        match (definition.activity, definition.quiescence) {
            // Only this branch reads the attribution-aware clock; the
            // one-sided branches below stay on `last_output_at`, which keeps
            // attribution inside its envelope however the gate was built.
            (Some(activity), Some(quiescence)) => {
                // `in_activity_band` alone answers "did output arrive recently",
                // not "is that arrival still trustworthy": a screen loss leaves
                // `activity_output_at` untouched (see `degrade_after_screen_loss`), so
                // without the trust check a stale open band would report activity
                // purely from elapsed time right after a forced `ScreenLost`. An
                // untrusted screen falls through as if nothing new arrived (Hold,
                // or the quiescence status once `after_ms` matures) -- quiescence
                // itself stays trust-independent.
                let in_activity_band = self.screen_trusted
                    && self.activity_output_at().is_some_and(|at| {
                        now.saturating_duration_since(at)
                            < Duration::from_millis(activity.window_ms)
                    });
                if in_activity_band {
                    RawJudgement::Status(declare_status(activity.status))
                } else if elapsed < Duration::from_millis(quiescence.after_ms) {
                    RawJudgement::Hold
                } else {
                    RawJudgement::Status(declare_status(quiescence.status))
                }
            }
            (Some(activity), None) => {
                if self.screen_trusted && elapsed < Duration::from_millis(activity.window_ms) {
                    RawJudgement::Status(declare_status(activity.status))
                } else {
                    RawJudgement::Status(self.unknown_from_screen_trust())
                }
            }
            (None, Some(quiescence)) => {
                if elapsed < Duration::from_millis(quiescence.after_ms) {
                    RawJudgement::Status(self.unknown_from_screen_trust())
                } else {
                    RawJudgement::Status(declare_status(quiescence.status))
                }
            }
            (None, None) => RawJudgement::Status(self.unknown_from_screen_trust()),
        }
    }

    /// The `Unknown` reason [`DetectionEngine::judge_by_time`]'s three
    /// data-less branches report (no time table at all, an activity-only
    /// definition past its window, or a quiescence-only definition still
    /// waiting): [`UnknownReason::ScreenLost`] while the screen is not
    /// trusted, [`UnknownReason::NoRuleMatched`] otherwise.
    fn unknown_from_screen_trust(&self) -> DetectedStatus {
        DetectedStatus::Unknown(if self.screen_trusted {
            UnknownReason::NoRuleMatched
        } else {
            UnknownReason::ScreenLost
        })
    }

    fn apply(&mut self, command: DetectorCommand) -> Option<DetectedStatus> {
        match command {
            DetectorCommand::Output => self.on_output(),
            DetectorCommand::Input(echo) => {
                self.on_input(echo);
                None
            }
            DetectorCommand::InterruptInput(echo) => {
                self.on_interrupt_input(echo);
                None
            }
            DetectorCommand::Press(press) => self.on_press(press),
            DetectorCommand::Exited => self.on_exit(),
            DetectorCommand::StatusEvent(status) => self.on_status_event(status),
            DetectorCommand::ExpectStatusReports(expected) => {
                self.expect_status_reports(expected);
                None
            }
            DetectorCommand::Resized => self.on_resized(),
            DetectorCommand::ResizeStarted => {
                self.on_resize_started();
                None
            }
            #[cfg(any(test, feature = "fault-injection"))]
            DetectorCommand::InjectPanic => fire_driver_panic_seam(),
        }
    }
}

/// The driver seam's failure, kept in its own item so that no `panic!` exists
/// in a build without the seam.
#[cfg(any(test, feature = "fault-injection"))]
#[allow(clippy::panic)] // the seam exists to make the driver's step panic
fn fire_driver_panic_seam() -> Option<DetectedStatus> {
    panic!("driver seam: simulated detection step panic");
}

/// Turns a bare [`WindowStatus`] read off a definition (a rule, `[activity]`,
/// `[quiescence]`) into a [`DetectedStatus`]: a
/// definition author may declare `unknown`
/// itself, and that declaration is [`UnknownReason::DeclaredUnknown`], not an
/// unreasoned value this crate has no way to build.
fn declare_status(status: WindowStatus) -> DetectedStatus {
    DetectedStatus::known(status).unwrap_or(DetectedStatus::Unknown(UnknownReason::DeclaredUnknown))
}

/// Shared boundary arithmetic for `next_deadline`.
fn boundary(from: Instant, offset_ms: u64) -> Option<Instant> {
    from.checked_add(Duration::from_millis(offset_ms))
}

fn min_deadline(current: Option<Instant>, candidate: Option<Instant>) -> Option<Instant> {
    match (current, candidate) {
        (Some(current), Some(candidate)) => Some(current.min(candidate)),
        (current, None) => current,
        (None, candidate) => candidate,
    }
}

/// A message for the driver task owning a [`DetectionEngine`].
#[derive(Debug)]
enum DetectorCommand {
    /// Output reached the model; any number of arrivals collapse into one
    /// pending command (see [`DetectorHandle::notify_output`]).
    Output,
    Input(InputEcho),
    InterruptInput(InputEcho),
    Press(NamedPress),
    Exited,
    StatusEvent(WindowStatus),
    ExpectStatusReports(ReportsExpected),
    Resized,
    ResizeStarted,
    /// Makes the step that takes it panic outside the screen's own guard,
    /// which ends the driver task; see [`DetectorHandle::inject_driver_panic`].
    #[cfg(any(test, feature = "fault-injection"))]
    InjectPanic,
}

/// One confirmed-status change as the driver task publishes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConfirmedStatus {
    /// The status just confirmed.
    pub status: DetectedStatus,
    /// When the engine first judged `status` from the evidence it was
    /// confirmed on, before any debounce held it back: the instant a
    /// reaction is attributed to. On the engine's Tokio clock, the same clock
    /// [`crate::waiter::StatusAt`] carries.
    pub evidence_since: Instant,
}

/// Async front end to a [`DetectionEngine`] running in its own task.
///
/// The notifiers are fire-and-forget and infallible: they are called from the
/// PTY read path, which must never fail or block because the detector task has
/// gone away.
#[derive(Debug)]
pub struct DetectorHandle {
    commands: mpsc::UnboundedSender<DetectorCommand>,
    /// An output arrival is queued and not yet taken up by the driver task.
    output_pending: Arc<AtomicBool>,
    report_watch: Arc<ReportWatch>,
    wait_seen: watch::Receiver<WaitSeen>,
    /// The engine's definition has a `[turn_end_key]`.
    has_turn_end_key: bool,
}

impl DetectorHandle {
    /// Starts the driver task for `engine` and returns the handle together
    /// with the stream of confirmed-status changes, each carrying when its
    /// evidence first appeared.
    ///
    /// Each event is applied on a blocking thread, one at a time, so waiting
    /// for the model's lock never holds up the async runtime.
    ///
    /// The task waits on the engine's next deadline, so a paused-clock test
    /// observes no spurious wakeups. It stops when the handle is dropped or
    /// the receiver is closed. The task keeps the span current at the call, so
    /// its log lines carry whatever identifies the window.
    pub fn spawn(engine: DetectionEngine) -> (Self, mpsc::UnboundedReceiver<ConfirmedStatus>) {
        let (command_tx, mut command_rx) = mpsc::unbounded_channel();
        let (status_tx, status_rx) = mpsc::unbounded_channel();
        let report_watch = Arc::clone(&engine.report_watch);
        let output_pending = Arc::new(AtomicBool::new(false));
        let has_turn_end_key = engine.turn_end_key().is_some();
        let (wait_seen_tx, wait_seen) = watch::channel(engine.wait_seen);

        let mut engine = engine;
        let pending = Arc::clone(&output_pending);
        tokio::spawn(
            async move {
                loop {
                    let deadline = engine.next_deadline();
                    let step = tokio::select! {
                        command = command_rx.recv() => match command {
                            Some(command) => {
                                // Cleared before the model is read, so an
                                // arrival after this point queues a new command.
                                if matches!(command, DetectorCommand::Output) {
                                    pending.store(false, Ordering::SeqCst);
                                }
                                Some(command)
                            }
                            None => break,
                        },
                        () = wait_until(deadline) => None,
                    };
                    let Some((stepped, changed)) = step_off_runtime(engine, step).await else {
                        break;
                    };
                    engine = stepped;
                    engine.publish_report_gap();
                    // Before the status, whose reader looks here for the
                    // dialog it was confirmed on.
                    wait_seen_tx.send_if_modified(|seen| {
                        let changed = *seen != engine.wait_seen;
                        *seen = engine.wait_seen;
                        changed
                    });
                    if let Some(status) = changed
                        && status_tx
                            .send(ConfirmedStatus {
                                status,
                                evidence_since: engine.raw.evidence_at(),
                            })
                            .is_err()
                    {
                        break;
                    }
                }
            }
            .instrument(tracing::Span::current()),
        );

        (
            Self {
                commands: command_tx,
                output_pending,
                report_watch,
                wait_seen,
                has_turn_end_key,
            },
            status_rx,
        )
    }

    /// Reports that output has reached the window's model (see
    /// [`DetectionEngine::on_output`]). Arrivals the driver task has not yet
    /// taken up collapse into one, so a flood queues no backlog.
    pub fn notify_output(&self) {
        if !self.output_pending.swap(true, Ordering::SeqCst) {
            self.send(DetectorCommand::Output);
        }
    }

    /// What the screen tells of the wait on the user besides its status; the
    /// channel closes with the driver task.
    #[must_use]
    pub fn wait_seen(&self) -> watch::Receiver<WaitSeen> {
        self.wait_seen.clone()
    }

    /// Reports an input write to the engine (see [`DetectionEngine::on_input`]).
    pub fn notify_input(&self, echo: InputEcho) {
        self.send(DetectorCommand::Input(echo));
    }

    /// Reports an interrupt's write to the engine (see
    /// [`DetectionEngine::on_interrupt_input`]).
    pub fn notify_interrupt_input(&self, echo: InputEcho) {
        self.send(DetectorCommand::InterruptInput(echo));
    }

    /// Reports a press of a named key, after the write's input notification
    /// and before the write (see [`DetectionEngine::on_press`]).
    pub fn notify_press(&self, press: NamedPress) {
        self.send(DetectorCommand::Press(press));
    }

    /// Reports that the daemon moved the CLI on without writing to it, which
    /// ends a press's hold as a submission does. Sent only when the
    /// definition has a `[turn_end_key]`, the only one a hold exists for, so
    /// every other window is left as it was.
    pub fn notify_cli_moved_on(&self) {
        if self.has_turn_end_key {
            self.send(DetectorCommand::Input(InputEcho::MayStartWork));
        }
    }

    /// Reports that a PTY resize was requested (see
    /// [`DetectionEngine::on_resize_started`]). Must be sent before the PTY
    /// resize itself so its effect is queued ahead of the redraw output it
    /// explains.
    pub fn notify_resize_started(&self) {
        self.send(DetectorCommand::ResizeStarted);
    }

    /// Reports that the child process exited (see
    /// [`DetectionEngine::on_exit`]).
    pub fn notify_exited(&self) {
        self.send(DetectorCommand::Exited);
    }

    /// Reports a structured-source event (see
    /// [`DetectionEngine::on_status_event`]).
    pub fn record_status_event(&self, status: WindowStatus) {
        self.send(DetectorCommand::StatusEvent(status));
    }

    /// Declares that the window's CLI is expected to report its turns (see
    /// [`DetectionEngine::expect_status_reports`]). Readable at once through
    /// [`DetectorHandle::reports_expected`]; the driver task is woken so its
    /// deadlines follow.
    pub fn expect_status_reports(&self, origin: ReportsExpected) {
        self.report_watch.expected.store(true, Ordering::SeqCst);
        self.send(DetectorCommand::ExpectStatusReports(origin));
    }

    /// Whether the window's CLI is expected to report its turns.
    #[must_use]
    pub fn reports_expected(&self) -> bool {
        self.report_watch.expected.load(Ordering::SeqCst)
    }

    /// Whether the absence of expected status reports is marked right now (see
    /// [`DetectionEngine::report_gap`]). Raised by the driver task at its own
    /// deadline, so it needs no event to rise.
    #[must_use]
    pub fn report_gap(&self) -> bool {
        self.report_watch.gap.load(Ordering::SeqCst)
    }

    /// Reports that the window's model was resized (see
    /// [`DetectionEngine::on_resized`]).
    pub fn notify_resized(&self) {
        self.send(DetectorCommand::Resized);
    }

    /// Makes the driver task's next step panic, which ends the task the way
    /// an engine fault outside the screen's guard would. Compiled for tests
    /// and behind the `fault-injection` feature only.
    #[cfg(any(test, feature = "fault-injection"))]
    pub fn inject_driver_panic(&self) {
        self.send(DetectorCommand::InjectPanic);
    }

    fn send(&self, command: DetectorCommand) {
        let _ = self.commands.send(command);
    }
}

/// Applies `command` to `engine` (a tick when `None`) on a blocking thread,
/// since reading the model waits on its lock while the window's output is
/// being fed. Hands the engine back with what the step confirmed; `None` when
/// the step could not run to completion (the runtime is shutting down).
async fn step_off_runtime(
    mut engine: DetectionEngine,
    command: Option<DetectorCommand>,
) -> Option<(DetectionEngine, Option<DetectedStatus>)> {
    let span = tracing::Span::current();
    tokio::task::spawn_blocking(move || {
        let changed = span.in_scope(|| match command {
            Some(command) => engine.apply(command),
            None => engine.on_tick(),
        });
        (engine, changed)
    })
    .await
    .ok()
}

async fn wait_until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests {
    //! A copy whose model was rebuilt degrades the confirmed status
    //! immediately, and only readings a rule closes the gate on are counted.
    //! The copies are built by hand, the way a holder sends them, because
    //! `tests/common/mod.rs` is not visible from `src`.

    use yagura_protocol::{
        InputModes, ScreenCell, ScreenCursor, ScreenLine, ScreenPush, ScreenRows,
    };

    use super::*;
    use crate::detector::definition::parse_definition;

    /// Rules-only definition: with neither `[activity]` nor `[quiescence]`,
    /// the confirmed status is decided by rule matching alone, so reaching a
    /// non-`Unknown` confirmed state takes exactly two steps (one matching
    /// copy, then `confirm_ms` of paused time) with no time band to race.
    const RULES_ONLY_DEF: &str = r#"
schema_version = 1
name = "test-rules-only"

[debounce]
confirm_ms = 300

[[rules]]
status = "idle"
pattern = '[$#>]\s*$'
priority = 1
region = "bottom"
"#;

    /// `RULES_ONLY_DEF`'s `[debounce] confirm_ms`.
    const CONFIRM_MS: u64 = 300;

    /// The rule-matching prompt that drives the engine to a confirmed `Idle`.
    const PROMPT: &str = "PS C:\\work>";

    /// Applies a whole copy numbered `number` of a model of `generation`,
    /// sized `cols` x `rows`, showing `text` on its top row.
    fn show(copy: &SharedCopy, number: u64, generation: u64, (cols, rows): (u16, u16), text: &str) {
        let cells: Vec<ScreenCell> = text
            .chars()
            .enumerate()
            .map(|(col, c)| ScreenCell {
                col: u16::try_from(col).unwrap(),
                c,
                zerowidth: Vec::new(),
                dim: false,
                wide: false,
            })
            .collect();
        let width = u16::try_from(cells.len()).unwrap();
        copy.apply(
            vec![ScreenRows {
                number,
                lines: vec![ScreenLine {
                    line: 0,
                    cells,
                    wraps: false,
                }],
            }],
            ScreenPush {
                number,
                full: true,
                cols,
                rows,
                cursor: ScreenCursor {
                    line: 0,
                    col: width,
                    input_needs_wrap: false,
                },
                cursor_hidden: false,
                sync_open: false,
                input_modes: InputModes::default(),
                generation,
                outputs_fed: number,
            },
        )
        .unwrap();
    }

    #[tokio::test]
    async fn a_resize_that_rebuilds_the_screen_confirms_unknown_immediately() {
        tokio::time::pause();
        let config = DaemonConfig::default();
        let definition = parse_definition(RULES_ONLY_DEF).expect("the fixture definition parses");
        let copy = SharedCopy::default();
        show(&copy, 1, 0, (80, 24), PROMPT);
        let mut engine = DetectionEngine::new(Some(definition), &config, copy.clone());

        engine.on_output();
        tokio::time::advance(Duration::from_millis(CONFIRM_MS)).await;
        assert_eq!(
            engine.on_tick(),
            Some(DetectedStatus::Idle),
            "the starting state must be a confirmed non-Unknown status"
        );

        // The screen at the new size comes from a model that had to be
        // rebuilt blank.
        show(&copy, 2, 1, (60, 20), "");
        assert_eq!(
            engine.on_resized(),
            Some(DetectedStatus::Unknown(UnknownReason::ScreenLost)),
            "a rebuilt screen must drop the confirmed status to Unknown at once, and resize must \
             report that change to its caller"
        );
        assert_eq!(engine.status(), WindowStatus::Unknown);
    }
}
