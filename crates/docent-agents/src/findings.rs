//! What a review lens's agent reports (PLAN §5.5): the reply it is told to
//! give, and reading that reply, which is untrusted.

use docent_store::Side;

/// The most findings read from one reply. No one goes through more.
pub const MAX_FINDINGS: usize = 50;

/// How a review lens's agent is told to reply. Kept beside what reads it.
pub const REPLY_FORMAT: &str = r#"End your reply with your findings, as one JSON block and nothing after it:

```json
{
  "findings": [
    {
      "file": "src/cart.ts",
      "side": "RIGHT",
      "start_line": 41,
      "end_line": 43,
      "severity": "high",
      "category": "edge cases",
      "title": "An empty cart crashes checkout",
      "explanation": "`items[0]` is undefined when the cart is empty, so `total()` throws.",
      "suggestion": "if (items.length === 0) return 0;"
    }
  ]
}
```

- `file`: the path from the top of the repo, as the list of changed files has it. For a renamed file, its new path.
- `side`: `RIGHT` for lines as they are with the pull request applied, `LEFT` for lines as they were before it, such as deleted ones.
- `start_line` and `end_line`: the first and last line, counting from 1 in the whole file on that side. The same number twice for one line.
- `severity`: `high`, `medium` or `low`.
- `title`: one short line. `explanation`: Markdown.
- `suggestion`: optional. The code to put in place of exactly those lines, and only for the `RIGHT` side.

Put the most important findings first, and give at most 50. If you found nothing, reply with an empty list: `{"findings": []}`."#;

/// How much a finding matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    High,
    Medium,
    Low,
}

/// One thing a lens's agent found. All of it is the agent's word: whether
/// the file has those lines is still to be checked.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Finding {
    pub file: String,
    pub side: Side,
    /// Counting from 1, but the agent may say 0, or an end before the start.
    pub start_line: u64,
    pub end_line: u64,
    pub severity: Severity,
    /// In the lens's own words.
    pub category: String,
    pub title: String,
    /// Markdown.
    pub explanation: String,
    /// What to put in place of the lines.
    pub suggestion: Option<String>,
}

/// The findings in a reply that could be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Findings {
    /// The first [`MAX_FINDINGS`], in the agent's order.
    pub findings: Vec<Finding>,
    /// How many more there were.
    pub dropped: usize,
}

/// Why a reply isn't findings.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MalformedReply {
    #[error("The reply doesn't end with a JSON block.")]
    NoJson,
    #[error("The reply's JSON isn't a list of findings: {0}")]
    Invalid(String),
}

/// Reads the findings from a whole reply.
pub fn parse_findings(reply: &str) -> Result<Findings, MalformedReply> {
    #[derive(serde::Deserialize)]
    struct Block {
        findings: Vec<Finding>,
    }
    let json = last_block(reply).ok_or(MalformedReply::NoJson)?.trim();
    // Serde would take a list of a struct's fields for the struct.
    if !json.starts_with('{') {
        let why = "it isn't an object".to_string();
        return Err(MalformedReply::Invalid(why));
    }
    let Block { mut findings } =
        serde_json::from_str(json).map_err(|err| MalformedReply::Invalid(err.to_string()))?;
    let dropped = findings.len().saturating_sub(MAX_FINDINGS);
    findings.truncate(MAX_FINDINGS);
    Ok(Findings { findings, dropped })
}

/// What is in the JSON block that `reply` ends with, or all of a reply that
/// is JSON and nothing else.
fn last_block(reply: &str) -> Option<&str> {
    let reply = reply.trim();
    if reply.starts_with('{') {
        return Some(reply);
    }
    let (before, close) = reply.rsplit_once('\n')?;
    if close.trim() != "```" {
        return None;
    }
    let mut start = before.len();
    for line in before.rsplit('\n') {
        let inside = start;
        start = start.saturating_sub(line.len() + 1);
        // At the end of a line, as what the agent said before it used a tool
        // may run into the block.
        if line.trim().to_ascii_lowercase().ends_with("```json") {
            return before.get(inside..);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn finding() -> Value {
        json!({
            "file": "src/a.rs",
            "side": "RIGHT",
            "start_line": 3,
            "end_line": 4,
            "severity": "high",
            "category": "correctness",
            "title": "Off by one",
            "explanation": "The last row is skipped.",
            "suggestion": "0..=rows",
        })
    }

    /// A reply with `findings`, after some prose.
    fn reply(findings: Value) -> String {
        let block = json!({ "findings": findings });
        format!("I read the diff.\n\n```json\n{block:#}\n```\n")
    }

    /// `finding()` with `key` set to `value`.
    fn with(key: &str, value: Value) -> Value {
        let mut finding = finding();
        finding[key] = value;
        finding
    }

    fn without(key: &str) -> Value {
        let mut finding = finding();
        finding.as_object_mut().unwrap().remove(key);
        finding
    }

    fn one(reply: &str) -> Finding {
        let mut found = parse_findings(reply).expect("reads").findings;
        assert_eq!(found.len(), 1);
        found.remove(0)
    }

    #[test]
    fn a_finding_is_read_from_the_block_at_the_end() {
        let expected = Finding {
            file: "src/a.rs".into(),
            side: Side::Right,
            start_line: 3,
            end_line: 4,
            severity: Severity::High,
            category: "correctness".into(),
            title: "Off by one".into(),
            explanation: "The last row is skipped.".into(),
            suggestion: Some("0..=rows".into()),
        };

        assert_eq!(one(&reply(json!([finding()]))), expected);
        let windows = reply(json!([finding()])).replace('\n', "\r\n");
        assert_eq!(one(&windows), expected);
    }

    /// Docent joins what an agent says before and after it uses a tool with
    /// nothing between.
    #[test]
    fn the_block_may_start_right_after_other_text() {
        let reply = reply(json!([finding()])).replace("diff.\n\n", "callers.");
        assert!(reply.contains("callers.```json\n"));

        assert_eq!(one(&reply).title, "Off by one");
    }

    #[test]
    fn a_suggestion_is_optional() {
        for finding in [without("suggestion"), with("suggestion", Value::Null)] {
            assert_eq!(one(&reply(json!([finding]))).suggestion, None);
        }
    }

    #[test]
    fn the_left_side_and_the_other_severities_are_read() {
        let old = one(&reply(json!([with("side", json!("LEFT"))])));
        assert_eq!(old.side, Side::Left);
        for (said, severity) in [("medium", Severity::Medium), ("low", Severity::Low)] {
            let found = one(&reply(json!([with("severity", json!(said))])));
            assert_eq!(found.severity, severity);
        }
    }

    /// Lenses may have their own categories, and a later Docent more fields.
    #[test]
    fn an_unknown_category_or_field_is_fine() {
        let mut finding = with("category", json!("naming"));
        finding["confidence"] = json!(0.9);

        assert_eq!(one(&reply(json!([finding]))).category, "naming");
    }

    #[test]
    fn an_empty_list_is_no_findings_rather_than_malformed() {
        let none = Findings {
            findings: vec![],
            dropped: 0,
        };
        assert_eq!(parse_findings(&reply(json!([]))), Ok(none.clone()));
        assert_eq!(parse_findings("{\"findings\": []}\n"), Ok(none));
    }

    /// Strings in JSON have no line breaks of their own, so a fence inside
    /// one is never on a line by itself.
    #[test]
    fn code_blocks_inside_a_finding_or_before_the_block_are_not_the_block() {
        let explanation = "Like so:\n```json\n{}\n```\nSee?";
        let block = reply(json!([with("explanation", json!(explanation))]));
        let reply = format!("It reads:\n```json\n{{\"findings\": []}}\n```\nbut:\n{block}");

        assert_eq!(one(&reply).explanation, explanation);
    }

    /// Quoting the PR must not pass for having found nothing.
    #[test]
    fn a_block_that_is_not_at_the_end_does_not_count() {
        let quoted = "The PR has\n```json\n{\"findings\": []}\n```\nwhich is odd.";

        assert_eq!(parse_findings(quoted), Err(MalformedReply::NoJson));
    }

    #[test]
    fn a_reply_with_no_json_is_malformed() {
        for reply in ["", "Looks good to me!", "```rust\nfn a() {}\n```"] {
            assert_eq!(
                parse_findings(reply),
                Err(MalformedReply::NoJson),
                "{reply}"
            );
        }
    }

    #[test]
    fn json_that_is_not_findings_is_malformed() {
        let mut bad = vec![
            "```json\n{\"findings\": [\n```".to_string(),
            "```json\n{}\n```".to_string(),
            "```json\n[]\n```".to_string(),
            "```json\n[[]]\n```".to_string(),
            "```json\n{\"findings\": null}\n```".to_string(),
            "```json\n```".to_string(),
            "{\"findings\": [".to_string(),
            reply(json!(["a"])),
            reply(json!([with("severity", json!("critical"))])),
            reply(json!([with("side", json!("both"))])),
            reply(json!([with("start_line", json!(-1))])),
            reply(json!([with("end_line", json!(1.5))])),
            reply(json!([with("start_line", json!("3"))])),
            // One good finding doesn't excuse a bad one.
            reply(json!([finding(), without("title")])),
        ];
        for key in [
            "file",
            "side",
            "start_line",
            "end_line",
            "severity",
            "category",
            "title",
            "explanation",
        ] {
            bad.push(reply(json!([without(key)])));
        }
        for reply in bad {
            let read = parse_findings(&reply);
            assert!(
                matches!(read, Err(MalformedReply::Invalid(_))),
                "{reply}: {read:?}"
            );
        }
    }

    /// Cut off mid-way, as a reply that ran out of tokens is.
    #[test]
    fn no_cut_of_a_reply_reads_as_findings() {
        let whole = reply(json!([finding()]));
        let end = whole.trim_end().len();
        for cut in 0..end {
            assert!(parse_findings(&whole[..cut]).is_err(), "{}", &whole[..cut]);
        }
    }

    #[test]
    fn deeply_nested_json_is_malformed_rather_than_a_crash() {
        let deep = format!("```json\n{}\n```", "[".repeat(200_000));
        assert!(parse_findings(&deep).is_err());
    }

    #[test]
    fn findings_over_the_limit_are_counted() {
        let many: Vec<_> = (0..MAX_FINDINGS + 3)
            .map(|i| with("title", json!(format!("{i}"))))
            .collect();

        let found = parse_findings(&reply(json!(many))).unwrap();

        assert_eq!(found.findings.len(), MAX_FINDINGS);
        assert_eq!(found.findings[0].title, "0");
        assert_eq!(found.dropped, 3);
    }

    /// The agent copies what it is shown.
    #[test]
    fn the_reply_format_shows_a_reply_that_reads() {
        let (_, example) = REPLY_FORMAT.split_once("\n\n").unwrap();
        let (example, _) = example.split_once("\n\n").unwrap();

        assert_eq!(one(example).file, "src/cart.ts");
        assert!(REPLY_FORMAT.contains(&format!("at most {MAX_FINDINGS}.")));
    }
}
