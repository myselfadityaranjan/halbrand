//! Everything that changes files on the disk, so that a test can look at the folder of a study
//! before each single change.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

/// Nothing, unless a test wants to look.
fn about_to_change() {
    #[cfg(feature = "for-tests")]
    watch::look();
}

pub(crate) fn make_folder(path: &Path) -> io::Result<()> {
    if !path.is_dir() {
        about_to_change();
    }
    fs::create_dir_all(path)
}

/// Opens an empty file that someone may hold, and creates it if it is missing.
pub(crate) fn open_lock(path: &Path) -> io::Result<File> {
    if !path.exists() {
        about_to_change();
    }
    let mut options = File::options();
    options.create(true).truncate(false).write(true).open(path)
}

/// Writes a file so that it is on the disk, not only on its way there, when this returns.
pub(crate) fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    about_to_change();
    let mut file = File::create(path)?;
    let (first, second) = bytes.split_at(bytes.len() / 2);
    file.write_all(first)?;
    about_to_change();
    file.write_all(second)?;
    file.sync_all()
}

pub(crate) fn rename(from: &Path, to: &Path) -> io::Result<()> {
    about_to_change();
    fs::rename(from, to)
}

pub(crate) fn remove_file(path: &Path) -> io::Result<()> {
    about_to_change();
    fs::remove_file(path)
}

pub(crate) fn remove_folder(path: &Path) -> io::Result<()> {
    about_to_change();
    fs::remove_dir_all(path)
}

/// Makes sure that a renamed file keeps its new name after a power cut.
pub(crate) fn sync_folder(path: &Path) -> io::Result<()> {
    // Windows cannot open a folder like a file, and does this by itself.
    if cfg!(unix) {
        File::open(path)?.sync_all()?;
    }
    Ok(())
}

/// For tests only: shows what a program would leave behind if it were killed.
#[cfg(feature = "for-tests")]
pub(crate) mod watch {
    use std::cell::RefCell;
    use std::rc::Rc;

    type Look = Rc<dyn Fn()>;

    thread_local! {
        static LOOK: RefCell<Option<Look>> = const { RefCell::new(None) };
    }

    pub(super) fn look() {
        let look = LOOK.with_borrow(Clone::clone);
        if let Some(look) = look {
            look();
        }
    }

    /// Does `work`, and calls `look` before each change that it makes to the disk, and halfway
    /// through each file. What `look` finds is what a program leaves that is killed then.
    pub fn before_each_change<T>(look: impl Fn() + 'static, work: impl FnOnce() -> T) -> T {
        LOOK.set(Some(Rc::new(look)));
        let done = work();
        LOOK.set(None);
        done
    }
}
