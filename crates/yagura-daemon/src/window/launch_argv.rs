//! The argv a window's spawn is handed, and whether a Windows start takes it:
//! the length is judged on that very argv, so what is judged is what starts.

use yagura_os::program::{self, Platform, Resolution, StartLength};

use super::{InjectionKind, PreparedInjection, WindowOpenError, injection_args_for};
use crate::mcp_registration::DisableLayer;

/// What [`spawn_argv`] hands the spawn.
pub(super) struct SpawnArgv {
    /// The argv the spawn is handed as it is.
    pub(super) argv: Vec<String>,
    /// Whether any of the `[hooks]` arguments is in `argv`.
    pub(super) hooks_injected: bool,
}

/// The argv a window running `command` (its `argv[0]` resolved to
/// `resolution`) is spawned with, its `injections` appended in order.
///
/// `drop_credentialed` leaves the `[hooks]` and `[mcp]` injections out, for a
/// window whose credentials file could not be written. `{env_refs}` is filled
/// with `env_refs`. An injection a command-interpreter shim would reinterpret
/// is left out. The settings that turn the other instances' bridges off
/// ([`DisableLayer::DenySettings`]) ride only on a launch none of whose
/// `[hooks]` arguments stayed: those hooks carry the same names, and the CLI
/// reads one set of settings. Each injection left out is logged once.
///
/// The arguments that turn the other instances' bridges off
/// ([`InjectionKind::BridgesOff`]) are kept or left out as one group, by
/// whether the start takes the argv with them
/// ([`program::windows_start_length`]): a deny table's are left out with a
/// warning, a listing's refuse the launch.
///
/// # Errors
///
/// [`WindowOpenError::SpawnFailed`] naming the line's length and limit when
/// the start would not take the argv even without those arguments, or when
/// a listing's arguments make it too long.
pub(super) fn spawn_argv(
    command: &[String],
    resolution: &Resolution,
    platform: Platform,
    injections: &[PreparedInjection],
    env_refs: &[&str],
    drop_credentialed: bool,
) -> Result<SpawnArgv, WindowOpenError> {
    let (kept, hooks_injected) =
        kept_injections(resolution, injections, env_refs, drop_credentialed);

    let assemble = |with_bridges: bool| {
        let mut full = command.to_vec();
        for injection in &kept {
            if with_bridges || !matches!(injection.kind, InjectionKind::BridgesOff { .. }) {
                full.extend(injection.args.iter().cloned());
            }
        }
        // `into_spawn_argv` (yagura-os) owns the CmdShim expansion in full,
        // whose `call` prefix depends on the trailing arguments, so each argv
        // is built by it whole.
        program::into_spawn_argv(resolution, &full, platform)
    };
    let base = assemble(false);
    if let StartLength::TooLong { chars, limit } =
        program::windows_start_length(resolution, &base, platform)
    {
        return Err(WindowOpenError::SpawnFailed(format!(
            "the launch is too long to start ({chars} characters, over the {limit} its start \
             takes); the window is not opened"
        )));
    }
    let Some(bridges) = bridges_off(&kept) else {
        return Ok(SpawnArgv {
            argv: base,
            hooks_injected,
        });
    };
    let full = assemble(true);
    let StartLength::TooLong { chars, limit } =
        program::windows_start_length(resolution, &full, platform)
    else {
        return Ok(SpawnArgv {
            argv: full,
            hooks_injected,
        });
    };
    if bridges.refuses {
        return Err(WindowOpenError::SpawnFailed(format!(
            "the launch would be too long to start with the {} other instances' bridge \
             registrations of this CLI turned off ({chars} characters, over the {limit} its \
             start takes); remove the registrations no longer used; the window is not opened",
            bridges.servers
        )));
    }
    tracing::warn!(
        servers = bridges.servers,
        chars,
        limit,
        "the launch would be too long to start with every other instance's bridge turned off \
         by name; the window opens without those arguments"
    );
    Ok(SpawnArgv {
        argv: base,
        hooks_injected,
    })
}

/// The `injections` that ride on a launch, as they are spawned, and whether
/// any `[hooks]` argument is among them: credentialed ones dropped when
/// `drop_credentialed`, `{env_refs}` filled, those a shim would reinterpret
/// left out, and the deny table's settings only without hooks.
fn kept_injections(
    resolution: &Resolution,
    injections: &[PreparedInjection],
    env_refs: &[&str],
    drop_credentialed: bool,
) -> (Vec<PreparedInjection>, bool) {
    let mut kept: Vec<PreparedInjection> = Vec::with_capacity(injections.len());
    for injection in injections {
        if drop_credentialed && matches!(injection.kind, InjectionKind::Hooks | InjectionKind::Mcp)
        {
            tracing::warn!(
                "dropped the {} injection: the window has no credentials file",
                injection.kind.label()
            );
            continue;
        }
        // Filled before the shim check, which judges the argument as spawned.
        let filled = PreparedInjection {
            kind: injection.kind,
            args: injection
                .args
                .iter()
                .map(|arg| crate::profile::fill_env_refs(arg, env_refs))
                .collect(),
        };
        // Judged once the hooks are known, so settings that would not ride
        // anyway are not reported as dropped.
        let args = if is_deny_settings(filled.kind) {
            filled.args
        } else {
            injection_args_for(resolution, &filled).to_vec()
        };
        kept.push(PreparedInjection {
            kind: filled.kind,
            args,
        });
    }
    let hooks_injected = kept
        .iter()
        .any(|injection| injection.kind == InjectionKind::Hooks && !injection.args.is_empty());
    let kept: Vec<PreparedInjection> = kept
        .into_iter()
        .filter(|injection| !(hooks_injected && is_deny_settings(injection.kind)))
        .map(|injection| {
            if !is_deny_settings(injection.kind) {
                return injection;
            }
            let args = injection_args_for(resolution, &injection).to_vec();
            PreparedInjection {
                kind: injection.kind,
                args,
            }
        })
        .collect();
    (kept, hooks_injected)
}

fn is_deny_settings(kind: InjectionKind) -> bool {
    matches!(
        kind,
        InjectionKind::BridgesOff {
            layer: DisableLayer::DenySettings,
            ..
        }
    )
}

/// The arguments in `kept` that turn the other instances' bridges off, taken
/// as one group.
struct BridgesOff {
    /// How many bridges they turn off: a listing's count when one is among
    /// them, since that is what a refusal asks to remove, else the most any
    /// one table turns off. Each table names the same other instances, so
    /// the counts are not added up.
    servers: usize,
    /// Whether a launch too long to start with them is refused rather than
    /// opened without them: a listing's names are the CLI's own registrations,
    /// which data directories left behind do not grow.
    refuses: bool,
}

/// `None` when no argument in `kept` turns a bridge off.
fn bridges_off(kept: &[PreparedInjection]) -> Option<BridgesOff> {
    kept.iter()
        .filter(|injection| !injection.args.is_empty())
        .filter_map(|injection| match injection.kind {
            InjectionKind::BridgesOff { layer, servers } => Some(BridgesOff {
                servers,
                refuses: layer == DisableLayer::List,
            }),
            _ => None,
        })
        .reduce(|group, next| match (group.refuses, next.refuses) {
            (true, false) => group,
            (false, true) => next,
            _ => BridgesOff {
                servers: group.servers.max(next.servers),
                refuses: group.refuses,
            },
        })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use yagura_os::program::{Platform, Resolution};

    use super::{SpawnArgv, spawn_argv};
    use crate::mcp_registration::DisableLayer;
    use crate::window::{InjectionKind, PreparedInjection, WindowOpenError};

    const DIRECT: &str = r"C:\bin\cli.exe";
    const COMSPEC: &str = r"C:\Windows\System32\cmd.exe";
    const SHIM: &str = r"C:\npm\cli.cmd";
    const CREATE_PROCESS_LIMIT: usize = 32_766;
    const CMD_LIMIT: usize = 8_191;

    /// Seven bridges, so the count a refusal names stands apart from its lengths.
    const SERVERS: [&str; 7] = [
        "yagura",
        "yagura-tmp-a",
        "yagura-tmp-b",
        "yagura-tmp-c",
        "yagura-tmp-d",
        "yagura-tmp-e",
        "yagura-tmp-f",
    ];

    fn strings(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| (*word).to_string()).collect()
    }

    fn injection(kind: InjectionKind, args: &[&str]) -> PreparedInjection {
        PreparedInjection {
            kind,
            args: strings(args),
        }
    }

    fn turn_off_args() -> Vec<String> {
        SERVERS
            .iter()
            .flat_map(|server| ["--turn-off".to_string(), (*server).to_string()])
            .collect()
    }

    fn bridges_off(layer: DisableLayer) -> PreparedInjection {
        PreparedInjection {
            kind: InjectionKind::BridgesOff {
                layer,
                servers: SERVERS.len(),
            },
            args: turn_off_args(),
        }
    }

    fn direct() -> Resolution {
        Resolution::Direct(PathBuf::from(DIRECT))
    }

    fn shim() -> Resolution {
        Resolution::CmdShim {
            comspec: PathBuf::from(COMSPEC),
            shim: PathBuf::from(SHIM),
        }
    }

    /// The words a Windows start of `resolution` puts before the command's own arguments.
    fn started_as(resolution: &Resolution, program: &str) -> Vec<String> {
        match resolution {
            Resolution::Direct(_) => strings(&[DIRECT]),
            Resolution::CmdShim { .. } => strings(&[COMSPEC, "/d", "/c", SHIM]),
            Resolution::NotFound => vec![program.to_string()],
        }
    }

    /// The length of the command line `words` start with on Windows, added up here: each
    /// word as written, or quoted with its quotes escaped when it holds a space or a
    /// quote, and one space between two words.
    fn line_chars(words: &[String]) -> usize {
        let word_chars = |word: &String| {
            let quoted = word.is_empty()
                || word
                    .chars()
                    .any(|c| matches!(c, ' ' | '\t' | '\n' | '\x0b' | '"'));
            if !quoted {
                return word.encode_utf16().count();
            }
            assert!(
                !word.contains('\\'),
                "a quoted word is added up only without backslashes: {word}"
            );
            word.encode_utf16().count() + word.matches('"').count() + 2
        };
        words.iter().map(word_chars).sum::<usize>() + words.len() - 1
    }

    /// A command of `program` and one padding word, whose start under `resolution`
    /// followed by `after` is a command line of `target` characters.
    fn padded(
        resolution: &Resolution,
        program: &str,
        after: &[String],
        target: usize,
    ) -> Vec<String> {
        let line = |pad: &str| {
            let mut words = started_as(resolution, program);
            words.push(pad.to_string());
            words.extend_from_slice(after);
            line_chars(&words)
        };
        let pad = "p".repeat(1 + target - line("p"));
        assert_eq!(
            line(&pad),
            target,
            "the padding makes the line {target} long"
        );
        vec![program.to_string(), pad]
    }

    /// What a Windows start of `command` under `resolution` is handed, with `after` last.
    fn expected(resolution: &Resolution, command: &[String], after: &[String]) -> Vec<String> {
        let mut argv = started_as(resolution, &command[0]);
        argv.extend_from_slice(&command[1..]);
        argv.extend_from_slice(after);
        argv
    }

    fn opened(result: Result<SpawnArgv, WindowOpenError>) -> SpawnArgv {
        result.unwrap_or_else(|err| panic!("the launch must start: {err}"))
    }

    /// The reason a refused launch gives, and the numbers it names.
    fn refused(result: Result<SpawnArgv, WindowOpenError>) -> (String, Vec<usize>) {
        match result {
            Err(WindowOpenError::SpawnFailed(reason)) => {
                let numbers = reason
                    .split(|c: char| !c.is_ascii_digit())
                    .filter(|run| !run.is_empty())
                    .map(|run| run.parse().unwrap())
                    .collect();
                (reason, numbers)
            }
            Err(other) => panic!("a launch too long is refused as a failed spawn: {other}"),
            Ok(started) => panic!("the launch must be refused, got {:?}", started.argv),
        }
    }

    #[test]
    fn a_launch_is_measured_after_its_environment_references_are_filled() {
        let name = format!("YAGURA_{}", "R".repeat(93));
        let filled = format!("{{\"{name}\":\"${{{name}}}\"}}");
        let mcp = strings(&["--mcp-config", "{env_refs}"]);
        let after = vec!["--mcp-config".to_string(), filled.clone()];
        let command = padded(&direct(), "cli", &after, CREATE_PROCESS_LIMIT - 1);
        let mut unfilled = expected(&direct(), &command, &mcp);
        unfilled.extend(turn_off_args());
        assert!(
            line_chars(&unfilled) <= CREATE_PROCESS_LIMIT,
            "before its references are filled the launch would fit with the arguments"
        );
        let injections = [
            injection(InjectionKind::Mcp, &["--mcp-config", "{env_refs}"]),
            bridges_off(DisableLayer::DenyArgs),
        ];

        let started = opened(spawn_argv(
            &command,
            &direct(),
            Platform::Windows,
            &injections,
            &[name.as_str()],
            false,
        ));

        assert_eq!(
            started.argv,
            expected(&direct(), &command, &after),
            "filled, the launch is too long for the arguments, which are left out"
        );
    }

    #[test]
    fn a_listed_launch_too_long_with_its_arguments_is_refused_naming_why() {
        let command = padded(&direct(), "cli", &turn_off_args(), CREATE_PROCESS_LIMIT + 1);

        let (reason, numbers) = refused(spawn_argv(
            &command,
            &direct(),
            Platform::Windows,
            &[bridges_off(DisableLayer::List)],
            &[],
            false,
        ));

        for number in [
            SERVERS.len(),
            CREATE_PROCESS_LIMIT + 1,
            CREATE_PROCESS_LIMIT,
        ] {
            assert!(
                numbers.contains(&number),
                "the reason names {number}: {reason}"
            );
        }

        // Settings beside the listing turn the same instances off again.
        let settings = PreparedInjection {
            kind: InjectionKind::BridgesOff {
                layer: DisableLayer::DenySettings,
                servers: SERVERS.len(),
            },
            args: strings(&["--settings", "deny.json"]),
        };
        let (reason, numbers) = refused(spawn_argv(
            &command,
            &direct(),
            Platform::Windows,
            &[bridges_off(DisableLayer::List), settings],
            &[],
            false,
        ));
        assert!(
            numbers.contains(&SERVERS.len()) && !numbers.contains(&(2 * SERVERS.len())),
            "each other instance is counted once: {reason}"
        );
    }

    #[test]
    fn a_shim_launch_is_measured_on_its_whole_outer_line_against_the_interpreters_limit() {
        let turn_off = turn_off_args();
        for (target, keeps) in [(CMD_LIMIT, true), (CMD_LIMIT + 1, false)] {
            let command = padded(&shim(), "cli", &turn_off, target);
            let deny = opened(spawn_argv(
                &command,
                &shim(),
                Platform::Windows,
                &[bridges_off(DisableLayer::DenyArgs)],
                &[],
                false,
            ));
            let kept = expected(&shim(), &command, &turn_off);
            let base = expected(&shim(), &command, &[]);
            assert_eq!(
                deny.argv,
                if keeps { kept.clone() } else { base },
                "an outer line of {target} characters"
            );
            let list = spawn_argv(
                &command,
                &shim(),
                Platform::Windows,
                &[bridges_off(DisableLayer::List)],
                &[],
                false,
            );
            if keeps {
                assert_eq!(
                    opened(list).argv,
                    kept,
                    "an outer line of {target} characters"
                );
            } else {
                let (reason, numbers) = refused(list);
                for number in [SERVERS.len(), CMD_LIMIT + 1, CMD_LIMIT] {
                    assert!(
                        numbers.contains(&number),
                        "the reason names {number}: {reason}"
                    );
                }
            }
        }

        let command = padded(&shim(), "cli", &[], CMD_LIMIT + 1);
        for layer in [DisableLayer::DenyArgs, DisableLayer::List] {
            let (reason, numbers) = refused(spawn_argv(
                &command,
                &shim(),
                Platform::Windows,
                &[bridges_off(layer)],
                &[],
                false,
            ));
            assert!(
                numbers.contains(&(CMD_LIMIT + 1)) && numbers.contains(&CMD_LIMIT),
                "{layer:?}: the reason is the line's own length: {reason}"
            );
            assert!(
                !numbers.contains(&SERVERS.len()),
                "{layer:?}: the reason is not the arguments: {reason}"
            );
        }
    }

    #[test]
    fn a_launch_within_its_start_keeps_its_arguments_before_the_launch_prompt() {
        let command = strings(&["cli", "--flag"]);
        for layer in [DisableLayer::DenyArgs, DisableLayer::List] {
            let started = opened(spawn_argv(
                &command,
                &direct(),
                Platform::Windows,
                &[
                    bridges_off(layer),
                    injection(InjectionKind::LaunchPrompt, &["do the task"]),
                ],
                &[],
                false,
            ));
            let mut after = turn_off_args();
            after.push("do the task".to_string());
            assert_eq!(
                started.argv,
                expected(&direct(), &command, &after),
                "{layer:?}"
            );
        }
    }

    #[test]
    fn a_window_without_its_credentials_file_drops_only_its_hooks_and_bridge() {
        let command = strings(&["cli"]);
        let injections = [
            injection(InjectionKind::Hooks, &["--settings", "hooks.json"]),
            injection(InjectionKind::Mcp, &["--mcp-config", "mcp.json"]),
            injection(InjectionKind::LaunchArgs, &["--keep"]),
            bridges_off(DisableLayer::DenyArgs),
        ];

        let started = opened(spawn_argv(
            &command,
            &direct(),
            Platform::Windows,
            &injections,
            &[],
            true,
        ));

        let mut after = strings(&["--keep"]);
        after.extend(turn_off_args());
        assert_eq!(started.argv, expected(&direct(), &command, &after));
        assert!(!started.hooks_injected);
    }

    #[test]
    fn a_unix_launch_keeps_its_arguments_whatever_its_length() {
        let command = vec!["cli".to_string(), "u".repeat(100_000)];
        let resolution = Resolution::Direct(PathBuf::from("/usr/bin/cli"));
        for layer in [DisableLayer::DenyArgs, DisableLayer::List] {
            let started = opened(spawn_argv(
                &command,
                &resolution,
                Platform::Unix,
                &[bridges_off(layer)],
                &[],
                false,
            ));
            let mut argv = command.clone();
            argv.extend(turn_off_args());
            assert_eq!(started.argv, argv, "{layer:?}");
        }
    }

    #[test]
    fn a_launch_too_long_without_its_arguments_is_refused_for_its_own_length() {
        let command = padded(&direct(), "cli", &[], CREATE_PROCESS_LIMIT + 1);
        let cases: [&[PreparedInjection]; 3] = [
            &[bridges_off(DisableLayer::DenyArgs)],
            &[bridges_off(DisableLayer::List)],
            &[],
        ];
        for injections in cases {
            let (reason, numbers) = refused(spawn_argv(
                &command,
                &direct(),
                Platform::Windows,
                injections,
                &[],
                false,
            ));
            assert!(
                numbers.contains(&(CREATE_PROCESS_LIMIT + 1))
                    && numbers.contains(&CREATE_PROCESS_LIMIT),
                "the reason is the line's own length: {reason}"
            );
            assert!(
                !numbers.contains(&SERVERS.len()),
                "the reason is not the arguments: {reason}"
            );
        }
    }

    #[test]
    fn a_program_not_found_is_measured_on_its_command_line_as_written() {
        let turn_off = turn_off_args();
        for program in ["cli", r"C:\elsewhere\cli.exe"] {
            for (target, keeps) in [
                (CREATE_PROCESS_LIMIT, true),
                (CREATE_PROCESS_LIMIT + 1, false),
            ] {
                let command = padded(&Resolution::NotFound, program, &turn_off, target);
                let deny = opened(spawn_argv(
                    &command,
                    &Resolution::NotFound,
                    Platform::Windows,
                    &[bridges_off(DisableLayer::DenyArgs)],
                    &[],
                    false,
                ));
                let kept = expected(&Resolution::NotFound, &command, &turn_off);
                let base = expected(&Resolution::NotFound, &command, &[]);
                assert_eq!(
                    deny.argv,
                    if keeps { kept.clone() } else { base },
                    "{program}: a line of {target} characters"
                );
                let list = spawn_argv(
                    &command,
                    &Resolution::NotFound,
                    Platform::Windows,
                    &[bridges_off(DisableLayer::List)],
                    &[],
                    false,
                );
                if keeps {
                    assert_eq!(opened(list).argv, kept, "{program}: {target} characters");
                } else {
                    let (reason, numbers) = refused(list);
                    assert!(
                        numbers.contains(&(CREATE_PROCESS_LIMIT + 1))
                            && numbers.contains(&CREATE_PROCESS_LIMIT),
                        "{program}: the reason names the length and the limit: {reason}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_settings_that_turn_bridges_off_ride_only_on_a_launch_without_its_hooks() {
        let command = strings(&["cli"]);
        let denied = r#"{"deniedMcpServers":[{"serverName":"yagura"}]}"#;
        let injections = [
            injection(InjectionKind::Hooks, &["--settings", "hooks.json"]),
            injection(
                InjectionKind::BridgesOff {
                    layer: DisableLayer::DenySettings,
                    servers: 1,
                },
                &["--settings", denied],
            ),
        ];

        let with_hooks = opened(spawn_argv(
            &command,
            &direct(),
            Platform::Windows,
            &injections,
            &[],
            false,
        ));
        let without_hooks = opened(spawn_argv(
            &command,
            &direct(),
            Platform::Windows,
            &injections,
            &[],
            true,
        ));

        assert_eq!(
            with_hooks.argv,
            expected(&direct(), &command, &strings(&["--settings", "hooks.json"])),
            "the hooks carry the denied servers themselves"
        );
        assert!(with_hooks.hooks_injected);
        assert_eq!(
            without_hooks.argv,
            expected(&direct(), &command, &strings(&["--settings", denied])),
            "without its hooks the launch carries them in settings of their own"
        );
        assert!(!without_hooks.hooks_injected);
    }
}
