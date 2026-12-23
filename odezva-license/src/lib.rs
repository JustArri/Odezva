//! The license every Odezva program is made under, baked into each one:
//! its terms, the licensor's required notice, and the commit it was built
//! from, so a copy tells what it may be used for and can be traced to them.

/// The license's SPDX identifier.
pub const SPDX: &str = "PolyForm-Noncommercial-1.0.0";

/// The license's name.
pub const NAME: &str = "PolyForm Noncommercial License 1.0.0";

/// Where the license's terms are published.
pub const URL: &str = "https://polyformproject.org/licenses/noncommercial/1.0.0";

/// The licensor's notice, which every copy must carry.
pub const REQUIRED_NOTICE: &str =
    "Required Notice: Copyright Samuel Trávníček (https://github.com/SuperiorArri/Odezva)";

/// The license file: the required notice, then the terms.
pub const TEXT: &str = include_str!("../../LICENSE.md");

/// The commit this program was built from, or "unrecorded".
pub const COMMIT: &str = env!("ODEZVA_COMMIT");

/// What each program warns at its start and in its version.
pub const WARNING: &str = "Odezva is licensed under the PolyForm Noncommercial License 1.0.0: \
    free for noncommercial purposes only; any commercial use needs a separate license from \
    the licensor. Run with --license for the terms.";

/// The stamp: the license, notice and build in one block that every program
/// keeps whole, so `strings` on a binary finds the terms its copy was made
/// under.
static STAMP: &str = concat!(
    "-----BEGIN ODEZVA LICENSE STAMP-----\n",
    "License: PolyForm-Noncommercial-1.0.0\n",
    "Commit: ",
    env!("ODEZVA_COMMIT"),
    "\n\n",
    include_str!("../../LICENSE.md"),
    "\n-----END ODEZVA LICENSE STAMP-----\n"
);

/// The stamp, read through a barrier the optimizer cannot see through, so
/// a program that calls this keeps it whole in its binary.
pub fn stamp() -> &'static str {
    std::hint::black_box(STAMP)
}

/// The version line of a program at `version`: its version, build and
/// license.
pub fn version_line(version: &str) -> String {
    format!("{version} (commit {COMMIT})\nLicensed under the {NAME}: noncommercial use only.")
}

/// The long version a program prints for --version, made once.
pub fn long_version(version: &str) -> &'static str {
    Box::leak(version_line(version).into_boxed_str())
}

/// The warning a program gives as it starts, keeping the stamp in it.
pub fn startup_warning() -> &'static str {
    stamp();
    WARNING
}

/// The license as a program prints it for --license: the terms, then the
/// build the copy is.
pub fn print(version: &str) {
    println!("{TEXT}");
    println!("This copy: version {version}, commit {COMMIT}.");
}

/// The license as the services give it over their API.
#[derive(Debug, Clone, serde::Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LicenseInfo {
    /// Its SPDX identifier.
    pub spdx: &'static str,
    /// Its name.
    pub name: &'static str,
    /// Where its terms are published.
    pub url: &'static str,
    /// The licensor's required notice.
    pub notice: &'static str,
    /// What it allows, in a sentence.
    pub warning: &'static str,
    /// The service's version.
    pub version: String,
    /// The commit the service was built from, or "unrecorded".
    pub commit: &'static str,
    /// The license file, notice and terms.
    pub text: &'static str,
}

impl LicenseInfo {
    /// The license of a program at `version`.
    pub fn new(version: &str) -> Self {
        Self {
            spdx: SPDX,
            name: NAME,
            url: URL,
            notice: REQUIRED_NOTICE,
            warning: WARNING,
            version: version.to_owned(),
            commit: COMMIT,
            text: TEXT,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_starts_with_the_notice_and_holds_the_terms() {
        assert!(TEXT.starts_with(REQUIRED_NOTICE));
        assert!(TEXT.contains(&format!("# {NAME}")));
        assert!(TEXT.contains(URL));
    }

    #[test]
    fn the_stamp_holds_the_whole_file() {
        assert!(stamp().contains(TEXT));
        assert!(stamp().contains(&format!("License: {SPDX}")));
    }
}
