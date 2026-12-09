//! Offline execution of source-bound and annotation-oracle programs.
use alr_models::research_proposition_program::{execute, ProgramCase};
use std::io::{self, BufRead, Read, Write};
fn main() -> anyhow::Result<()> {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    loop {
        let mut line = String::new();
        let n = (&mut input).take(1_000_001).read_line(&mut line)?;
        if n == 0 {
            break;
        }
        anyhow::ensure!(n <= 1_000_000, "oversized frame");
        let result = match serde_json::from_str::<ProgramCase>(&line) {
            Ok(case) => match execute(&case) {
                Ok(r) => serde_json::to_value(r)?,
                Err(e) => {
                    serde_json::json!({"status":"invalid_program","error":e.to_string(),"semantic_verified":false,"action_authorized":false})
                }
            },
            Err(e) => {
                serde_json::json!({"status":"invalid_input","error":e.to_string(),"semantic_verified":false,"action_authorized":false})
            }
        };
        serde_json::to_writer(&mut output, &result)?;
        writeln!(output)?;
        output.flush()?;
    }
    Ok(())
}
