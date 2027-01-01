//! A window that goes on with another's work: the user is told where the
//! other window's transcript is, and a new window is started with that place
//! and what to do next.
//!
//! Only an approver's connection, the user's own screen, is served. The place
//! is always the one the daemon keeps of the window: what the screen sends is
//! only held against it. The file is never opened; what stands there is told
//! from its name alone, link by link, each place judged local before it is
//! looked at ([`crate::transcript_place`]).

use std::sync::Arc;

use yagura_os::path_look::{LocalPlaces, MountTable, look_at};
use yagura_protocol::{
    CONTINUE_REQUEST_MAX_BYTES, Continuation, DaemonMessage, OnNameTaken, ProfileCapability,
    TranscriptBlock, TranscriptPlace, TranscriptUsual, normalize_to_lf, validate_multiline_text,
};

use super::mcp_registration::PathConversion;
use super::{
    ConnectionState, IpcServer, OpenDescription, OpenVerdict, OptionsFrom, Outbound,
    approver_only_msg, control, error_msg, limit_refusal_msg, no_launch_prompt_msg, open_planned,
    opened_message, window_not_found_msg, window_open_error_msg,
};
use crate::config::DaemonConfig;
use crate::guest_tool::{self, GuestTool};
use crate::handoff::compose_continue;
use crate::host_paths::EnvironmentTools;
use crate::profile::{self, LaunchOptionValues, Profile};
use crate::profile_delivery::launch_prompt_injection;
use crate::transcript::{PathForm, TranscriptPath};
use crate::transcript_place::{
    LaunchEnvironment, Trail, TrailEnd, host_form, host_path, is_on_host_itself, is_under,
    printed_look, renamed_path, usual_folder,
};
use crate::window::{WindowEntry, WindowProvenance};
use crate::window_table::WindowFacts;

/// A [`yagura_protocol::ClientMessage::ContinueWindow`] as it was sent.
pub(super) struct ContinueRequest {
    pub(super) window_id: String,
    pub(super) profile: String,
    pub(super) cwd: Option<String>,
    pub(super) request: String,
    pub(super) seen: TranscriptPlace,
}

/// A CLI's environment apart from the daemon's own host, with the profile's
/// tools that reach it.
struct Guest {
    environment: LaunchEnvironment,
    conversion: PathConversion,
    tools: EnvironmentTools,
}

/// Where a CLI reads its files: `None` is the daemon's own host.
type Site = Option<Guest>;

/// The tool that names the environment a launch with `conversion` runs in.
pub(super) fn identity_tool(conversion: &PathConversion) -> Option<GuestTool> {
    let tools = conversion.host_paths.environment()?;
    Some(conversion.tool(tools.identity()))
}

/// The environment `identity` names, `None` with one line logged when it
/// cannot be had: a window opens without it, and its transcript is then not
/// handed on.
pub(super) async fn launch_environment(
    config: &DaemonConfig,
    identity: Option<GuestTool>,
) -> Option<LaunchEnvironment> {
    let environment = guest_tool::run(config, identity?)
        .await
        .ok()
        .and_then(|printed| LaunchEnvironment::printed(&printed));
    if environment.is_none() {
        tracing::warn!(
            "the environment a CLI runs in could not be told, so no transcript is handed from it \
             or to it"
        );
    }
    environment
}

/// Runs `argv`, one of `guest`'s tools; `failed` when it prints nothing.
async fn printed(
    config: &DaemonConfig,
    guest: &Guest,
    argv: Vec<String>,
    failed: TranscriptBlock,
) -> Result<Vec<u8>, TranscriptBlock> {
    guest_tool::run(config, guest.conversion.tool(&argv))
        .await
        .map_err(|_| failed)
}

/// What stands at the end of `path`, a path of `site`.
async fn follow(
    config: &DaemonConfig,
    site: &Site,
    form: PathForm,
    path: &str,
) -> Result<TrailEnd, TranscriptBlock> {
    let unreadable = TranscriptBlock::Unreadable;
    let mut trail = Trail::from(form, path).ok_or(unreadable)?;
    let Some(guest) = site else {
        return tokio::task::spawn_blocking(move || {
            let places = LocalPlaces::read();
            loop {
                let asked = trail.next_path()?;
                if !places.holds(&asked) {
                    return Err(TranscriptBlock::OnNetwork);
                }
                if let Some(end) = trail.take(look_at(&asked))? {
                    return Ok(end);
                }
            }
        })
        .await
        .unwrap_or(Err(unreadable));
    };
    let name = &guest.environment.name;
    let table = printed(config, guest, guest.tools.mounts(name), unreadable).await?;
    let mounts = std::str::from_utf8(&table)
        .ok()
        .and_then(MountTable::parse)
        .ok_or(unreadable)?;
    loop {
        let asked = trail.next_path()?;
        if !mounts.holds(&asked) {
            return Err(TranscriptBlock::OnNetwork);
        }
        let look = printed(config, guest, guest.tools.look(name, &asked), unreadable).await?;
        if let Some(end) = trail.take(printed_look(&look))? {
            return Ok(end);
        }
    }
}

/// How `profile` reaches another environment, its tools run under `permits`;
/// `None` for a CLI on the daemon's own host.
fn conversion_of(
    profile: &Profile,
    permits: &Arc<tokio::sync::Semaphore>,
) -> Option<PathConversion> {
    Some(PathConversion {
        host_paths: profile.host_paths.clone()?,
        env: profile
            .env
            .iter()
            .map(|(key, value)| (key.into(), value.into()))
            .collect(),
        permits: Arc::clone(permits),
    })
}

/// Where the CLI of `entry`, launched from `source`, reads its files: the
/// environment kept when it was launched, or the daemon's host. A `path` it
/// wrote in another form than that place has is of neither.
///
/// # Errors
///
/// [`TranscriptBlock::EnvironmentUnknown`] when it cannot be told.
fn site_of_window(
    config: &DaemonConfig,
    permits: &Arc<tokio::sync::Semaphore>,
    entry: &WindowEntry,
    source: Option<&Profile>,
    path: &TranscriptPath,
) -> Result<Site, TranscriptBlock> {
    let unknown = TranscriptBlock::EnvironmentUnknown;
    // A profile that is gone no longer says where its CLI runs.
    if entry.launch_profile().is_some() && source.is_none() {
        return Err(unknown);
    }
    let conversion = source.and_then(|profile| conversion_of(profile, permits));
    let (site, form) = match (conversion, entry.environment()) {
        (None, None) => (None, host_form(config.host_os.platform())),
        (Some(conversion), Some(environment)) => {
            let guest = Guest {
                environment: environment.clone(),
                tools: conversion
                    .host_paths
                    .environment()
                    .cloned()
                    .ok_or(unknown)?,
                conversion,
            };
            (Some(guest), PathForm::Posix)
        }
        _ => return Err(unknown),
    };
    if path.form() == form {
        Ok(site)
    } else {
        Err(unknown)
    }
}

/// Where a launch of `receiver` would read its files now.
///
/// # Errors
///
/// [`TranscriptBlock::EnvironmentUnknown`] when it cannot be told.
async fn site_of_launch(
    config: &DaemonConfig,
    permits: &Arc<tokio::sync::Semaphore>,
    receiver: &Profile,
) -> Result<Site, TranscriptBlock> {
    let Some(conversion) = conversion_of(receiver, permits) else {
        return Ok(None);
    };
    let environment = launch_environment(config, identity_tool(&conversion)).await;
    let tools = conversion.host_paths.environment().cloned();
    environment
        .zip(tools)
        .map(|(environment, tools)| {
            Some(Guest {
                environment,
                conversion,
                tools,
            })
        })
        .ok_or(TranscriptBlock::EnvironmentUnknown)
}

/// The path a CLI at `receiver` reads the file at `path` by, a path of
/// `source` with no link in it; `None` when it is the same path.
///
/// # Errors
///
/// [`TranscriptBlock::NotConvertible`] unless it is sure to be the same file.
async fn path_for(
    config: &DaemonConfig,
    source: &Site,
    receiver: &Site,
    path: &str,
) -> Result<Option<String>, TranscriptBlock> {
    let failed = TranscriptBlock::NotConvertible;
    let platform = config.host_os.platform();
    let name = |site: &Site| site.as_ref().map(|guest| guest.environment.name.clone());
    if name(source) == name(receiver) {
        return Ok(None);
    }
    let on_host = match source {
        None => path.to_owned(),
        Some(guest) => {
            let own = &guest.environment.name;
            let line = printed(config, guest, guest.tools.to_host(own, path), failed).await?;
            host_path(platform, own, path, &line)?
        }
    };
    let Some(guest) = receiver else {
        return Ok(Some(on_host));
    };
    if !is_on_host_itself(platform, &on_host) {
        return Err(failed);
    }
    let convert = guest.conversion.host_paths.render(&on_host);
    let line = printed(config, guest, convert, failed).await?;
    let converted = crate::mcp_registration::validate_probe_output(&line).ok_or(failed)?;
    let renamed = renamed_path(platform, &on_host, &converted)?;
    // The names agree; the file must be there under them too.
    match follow(config, receiver, PathForm::Posix, &renamed).await {
        Ok(end) if !end.is_folder => Ok(Some(renamed)),
        _ => Err(failed),
    }
}

/// Whether the file at `end` is in one of the folders `source` keeps its
/// transcripts in, each followed as the file's own path was.
async fn usual_place(
    config: &DaemonConfig,
    source: Option<&Profile>,
    site: &Site,
    form: PathForm,
    end: &TrailEnd,
) -> TranscriptUsual {
    let home = match site {
        None => config.home_dir.as_ref().and_then(|home| home.to_str()),
        Some(guest) => Some(guest.environment.home.as_str()),
    };
    let folders = source.map_or(&[][..], |profile| &profile.transcript_folders);
    let Some(home) = home.filter(|_| !folders.is_empty()) else {
        return TranscriptUsual::Unknown;
    };
    for folder in folders {
        let Some(folder) = usual_folder(form, home, folder) else {
            return TranscriptUsual::Unknown;
        };
        if is_under(form, &end.real_path, &folder) {
            return TranscriptUsual::Inside;
        }
        if let Ok(real) = follow(config, site, form, &folder).await
            && is_under(form, &end.real_path, &real.real_path)
        {
            return TranscriptUsual::Inside;
        }
    }
    TranscriptUsual::Outside
}

/// What the daemon tells of a transcript's place.
struct Told {
    place: TranscriptPlace,
    block: Option<TranscriptBlock>,
}

impl IpcServer {
    /// Answers where the transcript of `window_id` is, and whether it can be
    /// handed to the CLI of `profile`.
    pub(super) async fn handle_get_transcript_place(
        &self,
        outbound: &Arc<Outbound>,
        state: &ConnectionState,
        window_id: &str,
        profile: Option<&str>,
    ) {
        if let Err(refusal) = control::require_approver(state.origin()) {
            outbound.reply(&approver_only_msg(refusal));
            return;
        }
        let Some(entry) = self.registry.get(window_id) else {
            outbound.reply(&window_not_found_msg());
            return;
        };
        let answer = match self.tell_place(&entry, profile).await {
            Ok(Told { place, block }) => DaemonMessage::TranscriptPlaceTold {
                window_id: window_id.to_owned(),
                place,
                block,
            },
            Err(message) => message,
        };
        outbound.reply(&answer);
    }

    /// Opens a window that goes on with another's work. Everything that can
    /// refuse it is decided before the window starts, the transcript's place
    /// last, so that what is handed over is what the user saw.
    pub(super) async fn handle_continue_window(
        &self,
        outbound: &Arc<Outbound>,
        state: &ConnectionState,
        request: ContinueRequest,
    ) {
        if let Err(refusal) = control::require_approver(state.origin()) {
            outbound.reply(&approver_only_msg(refusal));
            return;
        }
        let ContinueRequest {
            window_id,
            profile,
            cwd,
            request,
            seen,
        } = request;
        let request = normalize_to_lf(&request);
        let request = request.trim();
        if let Err(err) = validate_multiline_text(request, CONTINUE_REQUEST_MAX_BYTES) {
            outbound.reply(&error_msg("invalid_argument", &format!("request: {err}")));
            return;
        }
        let Some(entry) = self.registry.get(&window_id) else {
            outbound.reply(&window_not_found_msg());
            return;
        };
        let cwd = cwd.unwrap_or_else(|| entry.cwd().to_owned());
        let planned = self
            .plan_from_profile(
                &profile,
                Some(cwd),
                None,
                OnNameTaken::Number,
                LaunchOptionValues::default(),
                OptionsFrom::Caller,
            )
            .await;
        let mut planned = match planned {
            Ok(planned) => planned,
            Err(message) => {
                outbound.reply(&message);
                return;
            }
        };
        if let Some(limit) = planned.limit(ProfileCapability::LaunchPrompt) {
            outbound.reply(&limit_refusal_msg(limit));
            return;
        }
        let cwd = match self.registry.check_open_request(&planned.request) {
            Ok(cwd) => cwd,
            Err(err) => {
                outbound.reply(&window_open_error_msg(&err));
                return;
            }
        };
        let told = match self.tell_place(&entry, Some(&profile)).await {
            Ok(told) => told,
            Err(message) => {
                outbound.reply(&message);
                return;
            }
        };
        if told.block.is_some() || told.place != seen {
            outbound.reply(&error_msg(
                "transcript_changed",
                "nothing was opened: the transcript is not where it was shown to be, or can no \
                 longer be handed over",
            ));
            return;
        }
        let from = entry.name();
        let record = told.place.handed_path.as_ref().unwrap_or(&told.place.path);
        let text = compose_continue(&from, record, request);
        let prompt = planned
            .delivery
            .as_ref()
            .and_then(|delivery| launch_prompt_injection(delivery, &text));
        let Some(prompt) = prompt else {
            outbound.reply(&no_launch_prompt_msg());
            return;
        };
        planned.injections.push(prompt);
        let provenance = WindowProvenance {
            facts: WindowFacts {
                continues: Some(Continuation {
                    window_id,
                    name: from,
                    started: false,
                }),
                ..WindowFacts::default()
            },
            ..WindowProvenance::default()
        };
        let description = OpenDescription::for_profile(&profile, None, Some(&cwd), None);
        let registry = Arc::clone(&self.registry);
        let config = self.config.clone();
        let answer = Arc::clone(outbound);
        self.open_when_permitted(outbound, state, &description, move |verdict| async move {
            let message = match verdict {
                OpenVerdict::Approved(permit) => {
                    match open_planned(&registry, &config, planned, provenance, permit).await {
                        Ok(opened) => opened_message(opened),
                        Err(err) => window_open_error_msg(&err),
                    }
                }
                OpenVerdict::Refused(message) => message,
            };
            answer.reply(&message);
        })
        .await;
    }

    /// The place of the transcript of `entry`, and with `receiver` whether its
    /// CLI can be handed it.
    ///
    /// # Errors
    ///
    /// The refusal to answer with when no place is known, or `receiver` names
    /// no profile.
    // The error is the wire message itself, as in `plan_from_profile`.
    #[allow(clippy::result_large_err)]
    async fn tell_place(
        &self,
        entry: &WindowEntry,
        receiver: Option<&str>,
    ) -> Result<Told, DaemonMessage> {
        let Some(path) = entry.transcript() else {
            return Err(error_msg(
                "transcript_unknown",
                "the window's CLI has not told where its transcript is",
            ));
        };
        let source = match entry.launch_profile() {
            Some(profile) => self.read_whole_profile(profile).await,
            None => None,
        };
        let receiver = match receiver {
            Some(id) => match self.read_whole_profile(id).await {
                Some(receiver) => Some(receiver),
                None => {
                    return Err(super::profile_launch_error_msg(
                        &profile::ProfileLaunchError::UnknownProfile,
                    ));
                }
            },
            None => None,
        };
        let mut place = TranscriptPlace {
            path: path.as_str().to_owned(),
            real_path: None,
            handed_path: None,
            usual: TranscriptUsual::Unknown,
            environment: entry.environment().map(|own| own.name.clone()),
        };
        let block = self
            .examine(&mut place, entry, &path, source.as_ref(), receiver.as_ref())
            .await
            .err();
        Ok(Told { place, block })
    }

    /// Fills in `place`, that of `path`, as far as it can be told.
    ///
    /// # Errors
    ///
    /// Why it cannot be handed over.
    async fn examine(
        &self,
        place: &mut TranscriptPlace,
        entry: &WindowEntry,
        path: &TranscriptPath,
        source: Option<&Profile>,
        receiver: Option<&Profile>,
    ) -> Result<(), TranscriptBlock> {
        let config = &self.config;
        let permits = &self.mcp_launch_listings;
        let site = site_of_window(config, permits, entry, source, path)?;
        let end = follow(config, &site, path.form(), path.as_str()).await?;
        if end.is_folder {
            return Err(TranscriptBlock::NotAFile);
        }
        // Shown to the user and handed over, so held to what the CLI's own
        // path is: a link may hold any character.
        if TranscriptPath::new(&end.real_path).is_none() {
            return Err(TranscriptBlock::Unreadable);
        }
        place.real_path = end.linked.then(|| end.real_path.clone());
        place.usual = usual_place(config, source, &site, path.form(), &end).await;
        if let Some(receiver) = receiver {
            let to = site_of_launch(config, permits, receiver).await?;
            place.handed_path = path_for(config, &site, &to, &end.real_path).await?;
        }
        Ok(())
    }

    /// The whole profile `profile_id`, `None` when it cannot be read.
    async fn read_whole_profile(&self, profile_id: &str) -> Option<Profile> {
        self.read_hook_profile(profile_id, |listed| Some(listed.profile.clone()))
            .await
    }
}
