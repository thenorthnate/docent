//! Links in forge Markdown, checked before they reach the user's browser.

use tauri::Url;

use crate::command_error::CommandError;

/// `link` as a URL that is safe to hand to the system's opener. Links come
/// from PR content, which is hostile (PLAN §5.6), so only absolute `http:` and
/// `https:` URLs pass: any other scheme could open a local file or start
/// another app. Open the URL returned, not `link`, so that what was checked is
/// what opens.
pub(crate) fn web_url(link: &str) -> Result<Url, CommandError> {
    let refused = || CommandError {
        kind: "link_refused",
        message: "Docent only opens links that start with http:// or https://.".to_string(),
    };
    let url = Url::parse(link).map_err(|_| refused())?;
    match url.scheme() {
        "http" | "https" => Ok(url),
        _ => Err(refused()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_links_are_accepted() {
        for link in [
            "https://github.com/octocat/Hello-World/pull/1?w=1#files",
            "http://example.com/",
        ] {
            assert_eq!(web_url(link).unwrap().as_str(), link);
        }
    }

    #[test]
    fn links_with_any_other_scheme_are_refused() {
        for link in [
            "file:///etc/passwd",
            "FILE:///Applications/Calculator.app",
            "javascript:alert(1)",
            "java\nscript:alert(1)",
            " javascript:alert(1)",
            "data:text/html,<script>alert(1)</script>",
            "mailto:mona@example.com",
            "vscode://file/etc/passwd",
            "smb://example.com/share",
            "httpsx://example.com",
            "view-source:https://example.com",
        ] {
            assert_eq!(web_url(link).unwrap_err().kind, "link_refused", "{link:?}");
        }
    }

    #[test]
    fn paths_and_relative_links_are_refused() {
        for link in [
            "",
            "/etc/passwd",
            "../docs/PLAN.md",
            "#usage",
            "//example.com/x",
            "-a Calculator",
            "https://",
        ] {
            assert_eq!(web_url(link).unwrap_err().kind, "link_refused", "{link:?}");
        }
    }
}
