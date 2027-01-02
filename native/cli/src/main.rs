mod mcp;
use gso_control::{call, reply, succeeded, Action, Command};
use std::process::ExitCode;

const USAGE: &str = "Game Session Overlay
Start the standard desktop host with --automation in this logon.
  gso status | actions | targets | trace
  gso execute ACTION [--target ID] [--revision N] [--dry-run]
  gso result REQUEST_ID | cancel REQUEST_ID
  gso mcp
  gso --version
Discover action IDs with 'gso actions'. Use 'gso targets' for session-select.
Execution applies changes unless --dry-run is set. MCP defaults to dry runs.";

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    match args.as_slice() {
        [] => println!("{USAGE}"),
        [flag] if matches!(flag.as_str(), "--help" | "help" | "-h") => println!("{USAGE}"),
        [flag] if matches!(flag.as_str(), "--version" | "version") => {
            println!("Game Session Overlay {}", env!("GSO_VERSION"))
        }
        [flag] if flag == "mcp" => {
            if let Err(error) = mcp::run().await {
                eprintln!("MCP error: {error}");
                return ExitCode::FAILURE;
            }
        }
        _ => {
            let Some(command) = parse(&args) else {
                println!(
                    "{}",
                    reply("Rejected", "Invalid arguments. See gso --help.")
                );
                return ExitCode::from(2);
            };
            let receipt = call(command).await;
            println!("{receipt}");
            if receipt["Outcome"] == "Unknown" {
                return ExitCode::from(3);
            }
            if !succeeded(&receipt) {
                return ExitCode::FAILURE;
            }
        }
    }
    ExitCode::SUCCESS
}

fn parse(args: &[String]) -> Option<Command> {
    Some(match args {
        [verb] if verb == "status" => Command::Status,
        [verb] if verb == "actions" => Command::Actions,
        [verb] if verb == "targets" => Command::Targets,
        [verb] if verb == "trace" => Command::Trace,
        [verb, id] if verb == "result" => Command::Result {
            request_id: id.clone(),
        },
        [verb, id] if verb == "cancel" => Command::Cancel {
            request_id: id.clone(),
        },
        [verb, action, options @ ..] if verb == "execute" => {
            let mut options = options.iter();
            let mut revision = None;
            let mut target = None;
            let mut dry_run = false;
            while let Some(flag) = options.next() {
                match flag.as_str() {
                    "--revision" if revision.is_none() => {
                        revision = Some(options.next()?.parse().ok()?)
                    }
                    "--target" if target.is_none() => {
                        let argument = options.next()?;
                        if argument.starts_with("--") {
                            return None;
                        }
                        target = Some(argument.clone());
                    }
                    "--dry-run" if !dry_run => dry_run = true,
                    _ => return None,
                }
            }
            Command::Execute {
                action: Action::parse(action, target)?,
                revision,
                dry_run,
            }
        }
        _ => return None,
    })
}

#[test]
fn cli_rejects_missing_or_ambiguous_options() {
    let command = |s: &str| parse(&s.split_whitespace().map(str::to_owned).collect::<Vec<_>>());
    for invalid in [
        "status x",
        "execute session-select --target --dry-run",
        "execute session-select --target id --target id",
        "execute overlay-hide --revision 1 --revision 2",
        "execute overlay-hide --dry",
        "execute profile:",
        "cancel",
        "execute session-clear --target anything",
    ] {
        assert_eq!(command(invalid), None, "{invalid}");
    }
    assert_eq!(
        command("execute session-select --revision 9 --dry-run --target abc"),
        Some(Command::Execute {
            action: Action::SelectWindow {
                target: "abc".into()
            },
            revision: Some(9),
            dry_run: true
        })
    );
}
