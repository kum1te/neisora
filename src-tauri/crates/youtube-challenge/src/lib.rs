use rquickjs::{CatchResultExt, Context, Runtime};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

const PLAYER_SCRIPT_LIMIT: usize = 4 * 1024 * 1024;
const CHALLENGE_LIMIT: usize = 64 * 1024;
const CHALLENGES_PER_TYPE_LIMIT: usize = 32;
const MEMORY_LIMIT: usize = 96 * 1024 * 1024;
const STACK_LIMIT: usize = 256 * 1024;
const EXECUTION_LIMIT: Duration = Duration::from_secs(3);

const EJS_CORE: &str = include_str!("../assets/ejs-0.8.0/yt.solver.core.min.js");
const EJS_LIB: &str = include_str!("../assets/ejs-0.8.0/yt.solver.lib.min.js");

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChallengeResults {
    pub signatures: HashMap<String, String>,
    pub throttles: HashMap<String, String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SolveError {
    PlayerScriptTooLarge,
    TooManyChallenges,
    ChallengeTooLarge,
    TimedOut,
    EngineFailure,
    InvalidSolverOutput,
}

/// Solve YouTube's `sig` and `n` transformations with the pinned yt-dlp-ejs bundle.
/// The QuickJS realm has no filesystem, process, network or other host APIs registered.
pub fn solve(
    player_js: &str,
    signatures: &[String],
    throttles: &[String],
) -> Result<ChallengeResults, SolveError> {
    solve_with_limit(player_js, signatures, throttles, EXECUTION_LIMIT)
}

fn solve_with_limit(
    player_js: &str,
    signatures: &[String],
    throttles: &[String],
    execution_limit: Duration,
) -> Result<ChallengeResults, SolveError> {
    validate_inputs(player_js, signatures, throttles)?;

    let mut requests = Vec::with_capacity(2);
    let mut request_types = Vec::with_capacity(2);
    if !signatures.is_empty() {
        requests.push(json!({"type":"sig","challenges":signatures}));
        request_types.push("sig");
    }
    if !throttles.is_empty() {
        requests.push(json!({"type":"n","challenges":throttles}));
        request_types.push("n");
    }
    let input = json!({
        "type": "player",
        "player": player_js,
        "requests": requests,
        "output_preprocessed": false,
    });
    let input_literal =
        serde_json::to_string(&input).map_err(|_| SolveError::InvalidSolverOutput)?;
    let source = format!(
        "{EJS_LIB}\nObject.assign(globalThis,lib);\n{EJS_CORE}\nJSON.stringify(jsc({input_literal}))"
    );

    let runtime = Runtime::new().map_err(|_| SolveError::EngineFailure)?;
    runtime.set_memory_limit(MEMORY_LIMIT);
    runtime.set_max_stack_size(STACK_LIMIT);

    let timed_out = Arc::new(AtomicBool::new(false));
    let interrupt_flag = timed_out.clone();
    let deadline = Instant::now() + execution_limit;
    runtime.set_interrupt_handler(Some(Box::new(move || {
        let expired = Instant::now() >= deadline;
        if expired {
            interrupt_flag.store(true, Ordering::Relaxed);
        }
        expired
    })));

    let context = Context::full(&runtime).map_err(|_| SolveError::EngineFailure)?;
    let output = context.with(|ctx| {
        ctx.eval::<String, _>(source)
            .catch(&ctx)
            .map_err(|_| SolveError::EngineFailure)
    });
    let output = match output {
        Ok(output) => output,
        Err(_) if timed_out.load(Ordering::Relaxed) => return Err(SolveError::TimedOut),
        Err(error) => return Err(error),
    };
    let output: Value =
        serde_json::from_str(&output).map_err(|_| SolveError::InvalidSolverOutput)?;
    parse_results(output, &request_types)
}

fn validate_inputs(
    player_js: &str,
    signatures: &[String],
    throttles: &[String],
) -> Result<(), SolveError> {
    if player_js.len() > PLAYER_SCRIPT_LIMIT {
        return Err(SolveError::PlayerScriptTooLarge);
    }
    for challenges in [signatures, throttles] {
        if challenges.len() > CHALLENGES_PER_TYPE_LIMIT {
            return Err(SolveError::TooManyChallenges);
        }
        if challenges
            .iter()
            .any(|challenge| challenge.len() > CHALLENGE_LIMIT)
        {
            return Err(SolveError::ChallengeTooLarge);
        }
    }
    Ok(())
}

fn parse_results(output: Value, request_types: &[&str]) -> Result<ChallengeResults, SolveError> {
    if output["type"].as_str() != Some("result") {
        return Err(SolveError::InvalidSolverOutput);
    }
    let responses = output["responses"]
        .as_array()
        .ok_or(SolveError::InvalidSolverOutput)?;
    if responses.len() != request_types.len() {
        return Err(SolveError::InvalidSolverOutput);
    }
    let mut results = ChallengeResults::default();
    for (response, challenge_type) in responses.iter().zip(request_types) {
        if response["type"].as_str() != Some("result") {
            // Keep a failed `sig` response from discarding an independently solved `n` response.
            continue;
        }
        let data = response["data"]
            .as_object()
            .ok_or(SolveError::InvalidSolverOutput)?;
        let target = match *challenge_type {
            "sig" => &mut results.signatures,
            "n" => &mut results.throttles,
            _ => return Err(SolveError::InvalidSolverOutput),
        };
        for (challenge, answer) in data {
            if let Some(answer) = answer.as_str() {
                target.insert(challenge.clone(), answer.to_owned());
            }
        }
    }
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SYNTHETIC_PLAYER: &str = r#"
      (function () {
        class ChallengeParams {
          constructor() { this.values = Object.create(null); }
          set(key, value) { this.values[key] = value; }
          get(key) { return this.values[key]; }
          transform() {
            if (typeof fetch !== "undefined" || typeof process !== "undefined") {
              throw new Error("host I/O API leaked");
            }
            if (this.get("s")) {
              this.set("s", encodeURIComponent(decodeURIComponent(this.get("s")).split("").reverse().join("")));
            }
            if (this.get("n")) {
              this.set("n", `n-${this.get("n")}`);
            }
          }
        }
        function challenge(_a, b, c) {
          const params = new ChallengeParams();
          params.set("alr", "yes");
          params.set(b, c);
          return params;
        }
      }).call(this);
    "#;

    #[test]
    fn bundled_ejs_solves_sig_and_n_inside_the_process() {
        let results = solve(SYNTHETIC_PLAYER, &["abcd".into()], &["slow".into()]).unwrap();
        assert_eq!(
            results.signatures.get("abcd").map(String::as_str),
            Some("dcba")
        );
        assert_eq!(
            results.throttles.get("slow").map(String::as_str),
            Some("n-slow")
        );
    }

    #[test]
    fn execution_is_interrupted_at_the_deadline() {
        let player = SYNTHETIC_PLAYER.replace(
            "if (this.get(\"s\")) {",
            "while (true) {} if (this.get(\"s\")) {",
        );
        assert_eq!(
            solve_with_limit(&player, &["abcd".into()], &[], Duration::from_millis(20)),
            Err(SolveError::TimedOut)
        );
    }

    #[test]
    fn input_sizes_and_challenge_counts_are_bounded() {
        assert_eq!(
            validate_inputs(&"x".repeat(PLAYER_SCRIPT_LIMIT + 1), &[], &[]),
            Err(SolveError::PlayerScriptTooLarge)
        );
        assert_eq!(
            validate_inputs(
                SYNTHETIC_PLAYER,
                &vec!["x".into(); CHALLENGES_PER_TYPE_LIMIT + 1],
                &[]
            ),
            Err(SolveError::TooManyChallenges)
        );
        assert_eq!(
            validate_inputs(SYNTHETIC_PLAYER, &["x".repeat(CHALLENGE_LIMIT + 1)], &[]),
            Err(SolveError::ChallengeTooLarge)
        );
    }
}
