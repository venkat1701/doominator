//! Which Git to start.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Git, as this person would get it.
///
/// On a Mac, `/usr/bin/git` only looks up the real one and starts that, which
/// takes longer than most of what Git is asked here. So it is looked up once.
pub fn git() -> &'static OsStr {
    static FOUND: OnceLock<OsString> = OnceLock::new();
    FOUND.get_or_init(|| {
        let real = cfg!(target_os = "macos").then(|| {
            let listed = std::env::var_os("PATH")?;
            let chosen = std::env::var_os("DEVELOPER_DIR").map(PathBuf::from);
            behind(&listed, chosen, Path::new("/"))
        });
        real.flatten().map_or_else(|| "git".into(), Into::into)
    })
}

/// The program `/usr/bin/git` would start, when that is the one in use.
fn behind(listed: &OsStr, chosen: Option<PathBuf>, root: &Path) -> Option<PathBuf> {
    let first = std::env::split_paths(listed)
        .map(|dir| dir.join("git"))
        .find(|path| path.is_file())?;
    if first != root.join("usr/bin/git") {
        return None;
    }
    // The order in which `xcode-select` looks.
    let dir = chosen
        .or_else(|| std::fs::read_link(root.join("var/db/xcode_select_link")).ok())
        .or_else(|| {
            [
                "Applications/Xcode.app/Contents/Developer",
                "Library/Developer/CommandLineTools",
            ]
            .map(|dir| root.join(dir))
            .into_iter()
            .find(|dir| dir.is_dir())
        })?;
    Some(dir.join("usr/bin/git")).filter(|git| git.is_file())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn finds_what_the_mac_launcher_starts_and_leaves_any_other_git_alone() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let put = |name: &str| {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "").unwrap();
            path
        };
        let bins = std::env::join_paths([root.join("opt/bin"), root.join("usr/bin")]).unwrap();
        put("usr/bin/git");
        assert_eq!(behind(&bins, None, root), None);
        let tools = put("Library/Developer/CommandLineTools/usr/bin/git");
        assert_eq!(behind(&bins, None, root), Some(tools));
        let own = put("Beta.app/usr/bin/git");
        let chosen = Some(root.join("Beta.app"));
        assert_eq!(behind(&bins, chosen, root), Some(own.clone()));
        std::fs::create_dir_all(root.join("var/db")).unwrap();
        std::os::unix::fs::symlink(root.join("Beta.app"), root.join("var/db/xcode_select_link"))
            .unwrap();
        assert_eq!(behind(&bins, None, root), Some(own));
        put("opt/bin/git");
        assert_eq!(behind(&bins, None, root), None);
    }
}
