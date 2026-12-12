//! Finding and fetching newer installers from VBuild's releases on GitHub.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use crate::version::Version;

pub const REPOSITORY: &str = "github.com/that-guy937/vbuild-releases";

const RELEASES: &str =
    "https://api.github.com/repos/that-guy937/vbuild-releases/releases?per_page=100";

/// Installers are only ever taken from the repository's own release files.
const DOWNLOADS: &str = "https://github.com/that-guy937/vbuild-releases/releases/download/";

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Update {
    pub version: Version,
    url: String,
    /// Bytes, as GitHub reports them.
    size: u64,
}

fn agent(https_only: bool) -> Agent {
    // Windows' own TLS and certificate store.
    let tls = TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    Agent::config_builder()
        .tls_config(tls)
        .https_only(https_only)
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_global(Some(Duration::from_secs(600)))
        // GitHub wants a user agent. It says nothing about the user.
        .user_agent(format!("VBuild/{}", Version::built().msi_version()))
        .build()
        .into()
}

/// What the repository's releases say about one version.
#[derive(Debug, PartialEq, Eq)]
pub struct Releases {
    /// That version has an installer among them.
    pub published: bool,
    /// The newest installer later than that version.
    pub newer: Option<Update>,
}

/// Reads GitHub's list of releases, taking only validly named installers.
fn survey(json: &str, current: Version) -> Result<Releases, String> {
    let releases: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("GitHub's reply made no sense: {e}"))?;
    let releases = releases.as_array().ok_or("GitHub's reply was not a list of releases")?;
    let installers: Vec<Update> = releases
        .iter()
        .filter(|release| release["draft"] != true)
        .filter_map(|release| release["assets"].as_array())
        .flatten()
        .filter_map(|asset| {
            let version = Version::from_installer_name(asset["name"].as_str()?)?;
            let url = asset["browser_download_url"].as_str()?;
            url.starts_with(DOWNLOADS).then(|| Update {
                version,
                url: url.to_owned(),
                size: asset["size"].as_u64().unwrap_or(0),
            })
        })
        .filter(|update| update.size > 0)
        .collect();
    Ok(Releases {
        published: installers.iter().any(|update| update.version == current),
        newer: installers
            .into_iter()
            .filter(|update| update.version > current)
            .max_by_key(|update| update.version),
    })
}

/// Asks GitHub whether `current` has been released, and for anything newer.
pub fn check(current: Version) -> Result<Releases, String> {
    let json = agent(true)
        .get(RELEASES)
        .header("Accept", "application/vnd.github+json")
        .config()
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .call()
        .and_then(|mut response| response.body_mut().read_to_string())
        .map_err(|e| e.to_string())?;
    survey(&json, current)
}

/// Downloads the installer into `dir` and returns where it is.
pub fn download(update: &Update, dir: &Path) -> Result<PathBuf, String> {
    // The name is rebuilt from the version, so nothing from the server names a file.
    let path = dir.join(update.version.installer_name());
    fetch(&agent(true), &update.url, update.size, &path)?;
    Ok(path)
}

/// Saves `url` to `path`, but only if all of it, and no more, arrives.
fn fetch(agent: &Agent, url: &str, size: u64, path: &Path) -> Result<(), String> {
    let response = agent.get(url).call().map_err(|e| e.to_string())?;
    let partial = path.with_extension("part");
    let save = || -> std::io::Result<u64> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut file = std::fs::File::create(&partial)?;
        let mut body = response.into_body().into_reader().take(size + 1);
        std::io::copy(&mut body, &mut file)
    };
    let result = match save() {
        Ok(received) if received == size => {
            std::fs::rename(&partial, path).map_err(|e| e.to_string())
        }
        Ok(_) => Err("The download was not the size GitHub listed.".to_owned()),
        Err(e) => Err(e.to_string()),
    };
    if result.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    result
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::net::TcpListener;

    use super::*;

    fn asset(name: &str) -> String {
        format!(r#"{{"name":"{name}","size":10,"browser_download_url":"{DOWNLOADS}tag/{name}"}}"#)
    }

    fn release(draft: bool, assets: &[String]) -> String {
        format!(r#"{{"draft":{draft},"assets":[{}]}}"#, assets.join(","))
    }

    #[test]
    fn picks_the_newest_valid_installer() {
        let current = Version::parse("1.0.0rβ").unwrap();
        let elsewhere = r#"{"name":"VBuild_1-9-0_a.msi","size":10,
            "browser_download_url":"https://example.com/VBuild_1-9-0_a.msi"}"#;
        let json = format!(
            "[{},{},{}]",
            release(false, &[asset("VBuild_1-0-0_a.msi"), asset("VBuild_1-0-0_g.msi")]),
            release(false, &[asset("VBuild_1-2-0_x.msi"), asset("VBuild_1-1-0_a.msi")]),
            release(true, &[asset("VBuild_1-8-0_a.msi"), elsewhere.to_owned()]),
        );
        let found = survey(&json, current).unwrap().newer.unwrap();
        assert_eq!(found.version.to_string(), "1.1.0rα");

        assert_eq!(survey(&json, found.version).unwrap().newer, None);
        assert_eq!(survey("[]", current).unwrap().newer, None);
        assert!(survey(r#"{"message":"Not Found"}"#, current).is_err());
    }

    #[test]
    fn knows_whether_a_version_has_been_released() {
        let json = format!(
            "[{},{}]",
            release(false, &[asset("VBuild_1-0-0_a.msi"), asset("VBuild_1-0-0_b.msi")]),
            release(true, &[asset("VBuild_1-0-0_g.msi")]),
        );
        let published = |v| survey(&json, Version::parse(v).unwrap()).unwrap().published;
        assert!(published("1.0.0rα") && published("1.0.0rβ"));
        // A draft has not been released yet, and nor has anything unlisted.
        assert!(!published("1.0.0rγ"));
        assert!(!published("1.0.1rα"));
    }

    /// Answers one request on this computer with `body`.
    fn serve(body: &'static [u8]) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0; 4096]);
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(body);
        });
        format!("http://{address}/file")
    }

    #[test]
    fn keeps_a_download_only_if_it_is_complete() {
        let dir = std::env::temp_dir().join(format!("vbuild-test-{}", std::process::id()));
        let path = dir.join("VBuild_1-0-1_a.msi");
        for wrong_size in [9, 11] {
            let url = serve(b"installer!");
            assert!(fetch(&agent(false), &url, wrong_size, &path).is_err());
            assert!(!path.exists() && !path.with_extension("part").exists());
        }
        fetch(&agent(false), &serve(b"installer!"), 10, &path).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"installer!");
        let _ = std::fs::remove_dir_all(dir);
    }
}
