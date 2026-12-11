//! VBuild's version names, such as `1.4.2rβ`, and the installer names that go with
//! them, such as `VBuild_1-4-2_b.msi`.

use std::fmt;

/// The version this copy was built as: `vbuild.version` in the project folder.
pub const BUILT: &str = include_str!("../vbuild.version");

/// The file beside the program that names the installed version.
pub const FILE_NAME: &str = "vbuild.version";

/// Super minor versions, oldest first, and the letters installer names use for them.
const GREEK: [char; 4] = ['α', 'β', 'γ', 'δ'];
const LATIN: [char; 4] = ['a', 'b', 'g', 'd'];

/// A `1.{major}.{minor}r{super minor}` version. Newer versions compare as greater.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    /// Position of the super minor letter: 0 is alpha, 3 is delta.
    pub revision: usize,
}

impl Version {
    /// Reads the form kept in `vbuild.version`. Anything else is `None`.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim_start_matches('\u{feff}').trim();
        let (numbers, letter) = text.strip_prefix("1.")?.split_once('r')?;
        let (major, minor) = numbers.split_once('.')?;
        Self::from_parts(major, minor, letter, &GREEK)
    }

    /// Reads `VBuild_1-{major}-{minor}_{a|b|g|d}.msi`. Anything else is `None`.
    pub fn from_installer_name(name: &str) -> Option<Self> {
        let stem = name.strip_prefix("VBuild_1-")?.strip_suffix(".msi")?;
        let (numbers, letter) = stem.split_once('_')?;
        let (major, minor) = numbers.split_once('-')?;
        Self::from_parts(major, minor, letter, &LATIN)
    }

    fn from_parts(major: &str, minor: &str, letter: &str, letters: &[char; 4]) -> Option<Self> {
        // The limits are Windows Installer's, which these become part of.
        let number = |text: &str, limit: u32| {
            let digits = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
            text.parse().ok().filter(|n| digits && *n <= limit)
        };
        let mut chars = letter.chars();
        let letter = chars.next()?;
        if chars.next().is_some() {
            return None;
        }
        Some(Self {
            major: number(major, 255)?,
            minor: number(minor, 65_535)?,
            revision: letters.iter().position(|l| *l == letter)?,
        })
    }

    pub fn installer_name(self) -> String {
        let letter = LATIN[self.revision];
        format!("VBuild_1-{}-{}_{letter}.msi", self.major, self.minor)
    }

    /// The numeric version Windows Installer is given. It has no room for the letter.
    pub fn msi_version(self) -> String {
        format!("1.{}.{}", self.major, self.minor)
    }

    pub fn built() -> Self {
        Self::parse(BUILT).unwrap_or_default()
    }

    /// The version named beside the running program, or the one it was built as.
    pub fn installed() -> Self {
        std::env::current_exe()
            .ok()
            .and_then(|exe| std::fs::read_to_string(exe.with_file_name(FILE_NAME)).ok())
            .and_then(|text| Self::parse(&text))
            .unwrap_or_else(Self::built)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let letter = GREEK[self.revision];
        write!(f, "1.{}.{}r{letter}", self.major, self.minor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_project_version_file_is_valid() {
        assert!(Version::parse(BUILT).is_some(), "vbuild.version holds {BUILT:?}");
    }

    #[test]
    fn names_go_both_ways() {
        let version = Version { major: 4, minor: 12, revision: 2 };
        assert_eq!(version.to_string(), "1.4.12rγ");
        assert_eq!(version.installer_name(), "VBuild_1-4-12_g.msi");
        assert_eq!(Version::parse("\u{feff}1.4.12rγ\r\n"), Some(version));
        assert_eq!(Version::from_installer_name("VBuild_1-4-12_g.msi"), Some(version));
    }

    #[test]
    fn anything_else_is_invalid() {
        for name in [
            "VBuild_1-0-0_c.msi",
            "VBuild_1-0-0_A.msi",
            "VBuild_1-0-0_ab.msi",
            "VBuild_1-0-0_α.msi",
            "VBuild_1-0-0.msi",
            "VBuild_2-0-0_a.msi",
            "VBuild_1-0-0-0_a.msi",
            "VBuild_1-+1-0_a.msi",
            "VBuild_1--0_a.msi",
            "VBuild_1-256-0_a.msi",
            "vbuild_1-0-0_a.msi",
            "VBuild_1-0-0_a.exe",
            "VBuildSetup.msi",
        ] {
            assert_eq!(Version::from_installer_name(name), None, "{name}");
        }
        for text in ["1.0.0", "1.0.0ra", "1.0.0rε", "2.0.0rα", "1.0rα", "1.0.0rαβ", ""] {
            assert_eq!(Version::parse(text), None, "{text}");
        }
    }

    #[test]
    fn newer_versions_compare_greater() {
        let v = |text| Version::parse(text).unwrap();
        assert!(v("1.0.0rβ") > v("1.0.0rα"));
        assert!(v("1.0.1rα") > v("1.0.0rδ"));
        assert!(v("1.1.0rα") > v("1.0.9rδ"));
        assert!(v("1.0.10rα") > v("1.0.9rα"));
    }
}
