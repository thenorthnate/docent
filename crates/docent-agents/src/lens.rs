//! Lenses: what an agent is asked to do, as Markdown files with frontmatter
//! (PLAN §4, §5.12). Explain, the PR summary and Bugs are the only ones so far.

/// A lens file: `key: value` lines between two `---` lines, then the prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lens {
    /// Names the lens for good, whatever it's called.
    pub id: String,
    /// What the UI calls it.
    pub name: String,
    /// The instructions. What they are about is added when the lens runs.
    pub prompt: String,
}

/// Why a file isn't a lens.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LensError {
    #[error("A lens starts with frontmatter between two --- lines.")]
    NoFrontmatter,
    #[error("This frontmatter line isn't `key: value`: {0}")]
    NotKeyValue(String),
    #[error("The lens's frontmatter has no {0}.")]
    Missing(&'static str),
    #[error("The lens has no prompt after its frontmatter.")]
    NoPrompt,
}

impl Lens {
    /// Reads a lens file. Keys it doesn't know are skipped, so a lens written
    /// for a later Docent still opens.
    pub fn parse(file: &str) -> Result<Self, LensError> {
        let mut lines = file.split_inclusive('\n');
        if lines.next().map(str::trim_end) != Some("---") {
            return Err(LensError::NoFrontmatter);
        }
        let (mut id, mut name) = (None, None);
        loop {
            let line = lines.next().ok_or(LensError::NoFrontmatter)?.trim();
            if line == "---" {
                break;
            }
            let Some((key, value)) = line.split_once(':') else {
                return Err(LensError::NotKeyValue(line.to_string()));
            };
            let value = Some(value.trim().to_string()).filter(|value| !value.is_empty());
            match key.trim() {
                "id" => id = value,
                "name" => name = value,
                _ => {}
            }
        }
        let prompt: String = lines.collect();
        let prompt = prompt.trim();
        if prompt.is_empty() {
            return Err(LensError::NoPrompt);
        }
        Ok(Self {
            id: id.ok_or(LensError::Missing("id"))?,
            name: name.ok_or(LensError::Missing("name"))?,
            prompt: prompt.to_string(),
        })
    }

    /// The built-in Explain lens.
    pub fn explain() -> Result<Self, LensError> {
        Self::parse(include_str!("../../../lenses/explain.md"))
    }

    /// The built-in instructions for a PR's summary.
    pub fn summary() -> Result<Self, LensError> {
        Self::parse(include_str!("../../../lenses/summary.md"))
    }

    /// The built-in Bugs lens.
    pub fn bugs() -> Result<Self, LensError> {
        Self::parse(include_str!("../../../lenses/bugs.md"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lens_is_its_frontmatter_and_the_prompt_after_it() {
        let file = "---\nid: explain\nname: Explain: a hunk\nfuture: 1\n---\n\nSay what.\n\n---\n\nThen why.\n";

        for file in [file.to_string(), file.replace('\n', "\r\n")] {
            let lens = Lens::parse(&file).expect("a lens");

            assert_eq!(lens.id, "explain");
            assert_eq!(lens.name, "Explain: a hunk");
            assert_eq!(
                lens.prompt.replace("\r\n", "\n"),
                "Say what.\n\n---\n\nThen why."
            );
        }
    }

    #[test]
    fn a_file_that_is_not_a_lens_says_why() {
        let cases = [
            ("Say what.", LensError::NoFrontmatter),
            ("---\nid: a\nname: A\n", LensError::NoFrontmatter),
            (
                "---\nid: a\nname\n---\nSay.",
                LensError::NotKeyValue("name".into()),
            ),
            ("---\nname: A\n---\nSay.", LensError::Missing("id")),
            ("---\nid: a\nname:\n---\nSay.", LensError::Missing("name")),
            ("---\nid: a\nname: A\n---\n \n", LensError::NoPrompt),
        ];
        for (file, expected) in cases {
            assert_eq!(Lens::parse(file), Err(expected), "{file}");
        }
    }

    #[test]
    fn the_built_in_lenses_are_valid() {
        let built_in = [
            (Lens::explain(), "explain", "Explain"),
            (Lens::summary(), "summary", "Summary"),
            (Lens::bugs(), "bugs", "Bugs"),
        ];
        for (lens, id, name) in built_in {
            let lens = lens.expect(id);

            assert_eq!((&*lens.id, &*lens.name), (id, name));
            assert!(lens.prompt.starts_with("You are helping"));
        }
    }
}
