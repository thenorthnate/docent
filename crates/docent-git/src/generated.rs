//! Which of a PR's files nobody wrote by hand, and each file's diff as text,
//! for what Docent tells an agent about a whole PR (PLAN §5.5).

use std::path::Path;

use crate::changed_files::is_full_sha;
use crate::runner::{NETWORK_TIMEOUT, TIMEOUT};
use crate::{ChangedFile, Git, GitError, PrWorktreePath};

/// Files that package managers write.
const LOCKFILES: [&str; 20] = [
    "Cargo.lock",
    "Gemfile.lock",
    "Package.resolved",
    "Pipfile.lock",
    "Podfile.lock",
    "bun.lock",
    "bun.lockb",
    "composer.lock",
    "deno.lock",
    "flake.lock",
    "go.sum",
    "gradle.lockfile",
    "mix.lock",
    "npm-shrinkwrap.json",
    "package-lock.json",
    "packages.lock.json",
    "pnpm-lock.yaml",
    "poetry.lock",
    "uv.lock",
    "yarn.lock",
];

/// How names end that code generators and bundlers use.
const GENERATED_ENDINGS: [&str; 9] = [
    ".designer.cs",
    ".g.cs",
    ".g.dart",
    ".min.css",
    ".min.js",
    ".pb.go",
    "_pb2.py",
    "_pb2_grpc.py",
    "_generated.go",
];

/// The attribute GitHub reads from `.gitattributes`.
const ATTRIBUTE: &str = "linguist-generated";

/// How many paths go to one `git check-attr`, to stay well inside the
/// system's limit on arguments.
const PATHS_PER_CALL: usize = 200;

impl Git {
    /// Whether each of `files` is a lockfile or generated, in order: what the
    /// repo's `linguist-generated` attribute says in the worktree at `dest`,
    /// or else its name.
    pub async fn generated(
        &self,
        clone: &Path,
        dest: &PrWorktreePath,
        files: &[ChangedFile],
    ) -> Result<Vec<bool>, GitError> {
        let worktree = self.checked_worktree(clone, dest).await?;
        let mut generated = Vec::with_capacity(files.len());
        for files in files.chunks(PATHS_PER_CALL) {
            let mut look = vec!["check-attr", "-z", ATTRIBUTE, "--"];
            look.extend(files.iter().map(|file| file.path.as_str()));
            let output = self.run_hardened_bytes(worktree, &look, TIMEOUT).await?;
            // `<path> NUL <attribute> NUL <value> NUL` for each path, in order.
            let fields: Vec<_> = output.split(|byte| *byte == 0).collect();
            let said = fields.as_chunks::<3>().0.iter().map(|record| record[2]);
            let before = generated.len();
            generated.extend(files.iter().zip(said).map(|(file, said)| match said {
                b"set" | b"true" => true,
                b"unset" | b"false" => false,
                _ => named_as_generated(&file.path),
            }));
            if generated.len() != before + files.len() {
                let why = "unexpected check-attr output";
                return Err(GitError::Failed(why.to_string()));
            }
        }
        Ok(generated)
    }

    /// How `file`, as [`Git::changed_files`] listed it, changes from
    /// `merge_base` to `head_sha`, as a unified diff. Empty if its name isn't
    /// UTF-8, as it can't be asked for.
    pub async fn file_patch(
        &self,
        clone: &Path,
        dest: &PrWorktreePath,
        merge_base: &str,
        head_sha: &str,
        file: &ChangedFile,
    ) -> Result<String, GitError> {
        for sha in [merge_base, head_sha] {
            if !is_full_sha(sha) {
                return Err(GitError::InvalidSha(sha.to_string()));
            }
        }
        let worktree = self.checked_worktree(clone, dest).await?;
        // Git only sees a rename when asked for both of its ends.
        let ends: Vec<_> = [Some(&file.path), file.old_path.as_ref()]
            .into_iter()
            .flatten()
            .collect();
        let mut paths: Vec<_> = ends
            .iter()
            .map(|path| format!(":(top,literal){path}"))
            .collect();
        // A path also matches what is in a folder of that name, such as one
        // that replaces the file.
        for path in &ends {
            let inside = format!("{path}/");
            if !ends.iter().any(|end| end.starts_with(&inside)) {
                paths.push(format!(":(top,exclude,literal){inside}"));
            }
        }
        // `--no-ext-diff` and `--no-textconv` stop attributes in the PR from
        // picking out a diff command that the user's config defines.
        let mut diff = vec![
            "diff-tree",
            "-r",
            "-M",
            "-p",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--end-of-options",
            merge_base,
            head_sha,
            "--",
        ];
        diff.extend(paths.iter().map(String::as_str));
        let output = self
            .run_hardened_bytes(worktree, &diff, NETWORK_TIMEOUT)
            .await?;
        Ok(String::from_utf8_lossy(&output).into_owned())
    }
}

/// Whether the name at the end of `path` is one that tools give their output.
fn named_as_generated(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    LOCKFILES.contains(&name)
        || name.contains(".generated.")
        || GENERATED_ENDINGS.iter().any(|end| name.ends_with(end))
}
