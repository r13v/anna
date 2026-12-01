use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::Serialize;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{AnnaError, ExportId, ExportMarkdown, Note, Result, annotated_png};

const RETENTION_SECONDS: u64 = 7 * 24 * 60 * 60;
const FINGERPRINT_VERSION: &[u8] = b"annotated-png-v2";

#[derive(Debug, Clone)]
pub struct DraftContents {
    pub notes: Vec<Note>,
    /// Where an unreadable draft was moved, so the user can recover it by hand.
    pub set_aside: Option<PathBuf>,
}

pub struct ExportItem<'a> {
    pub note: &'a Note,
    pub png: &'a [u8],
}

#[derive(Serialize)]
struct ExportEntry<'a> {
    id: Uuid,
    text: &'a str,
}

#[derive(Debug, Clone)]
pub struct ReviewStore {
    root: PathBuf,
}

impl ReviewStore {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn standard() -> Result<Self> {
        if let Ok(override_root) = env::var("ANNA_STORE_ROOT")
            && !override_root.is_empty()
        {
            return Ok(Self::new(PathBuf::from(override_root)));
        }

        let root = default_store_root()?;

        Ok(Self::new(root))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn exports_dir(&self) -> PathBuf {
        self.root.join("Exports")
    }

    fn sequence_path(&self) -> PathBuf {
        self.root.join("ExportSequence")
    }

    fn draft_dir(&self) -> PathBuf {
        self.root.join("Draft")
    }

    fn draft_notes_path(&self) -> PathBuf {
        self.draft_dir().join("Notes.json")
    }

    pub fn image_path(&self, id: Uuid) -> PathBuf {
        self.draft_dir().join(format!("{}.png", id.hyphenated()))
    }

    pub fn read_draft(&self) -> Result<DraftContents> {
        make_private_directory(&self.root)?;
        let notes_path = self.draft_notes_path();
        if !notes_path.exists() {
            return Ok(DraftContents {
                notes: Vec::new(),
                set_aside: None,
            });
        }

        let parsed = fs::read(&notes_path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Vec<Note>>(&bytes).ok());

        if let Some(notes) = parsed
            && notes.iter().all(|note| self.image_path(note.id).exists())
        {
            return Ok(DraftContents {
                notes,
                set_aside: None,
            });
        }

        let set_aside = self
            .root
            .join(format!("Draft-unreadable-{}", Uuid::new_v4().hyphenated()));
        fs::rename(self.draft_dir(), &set_aside)?;

        Ok(DraftContents {
            notes: Vec::new(),
            set_aside: Some(set_aside),
        })
    }

    /// Writes the screenshot before the note list refers to it, so every listed note has its image.
    pub fn add(&self, note: Note, png: &[u8], notes: &[Note]) -> Result<Vec<Note>> {
        make_private_directory(&self.draft_dir())?;
        atomic_write(&self.image_path(note.id), png)?;

        let mut updated = notes.to_vec();
        updated.push(note);
        self.save_draft(&updated)?;

        Ok(updated)
    }

    /// Removes the note from the list before its screenshot, so every listed note keeps its image.
    pub fn remove(&self, id: Uuid, notes: &[Note]) -> Result<Vec<Note>> {
        let updated: Vec<Note> = notes.iter().filter(|n| n.id != id).cloned().collect();
        self.save_draft(&updated)?;
        let _ = fs::remove_file(self.image_path(id));

        Ok(updated)
    }

    pub fn save_draft(&self, notes: &[Note]) -> Result<()> {
        make_private_directory(&self.draft_dir())?;
        let bytes = serde_json::to_vec(notes).map_err(|e| AnnaError::new(e.to_string()))?;
        atomic_write(&self.draft_notes_path(), &bytes)?;

        Ok(())
    }

    pub fn clear_draft(&self) -> Result<()> {
        match fs::remove_dir_all(self.draft_dir()) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    pub fn export(&self, items: &[ExportItem<'_>]) -> Result<String> {
        if items.is_empty() || items.iter().any(|item| item.note.text.trim().is_empty()) {
            return Err(AnnaError::new(
                "Write a comment for each capture before exporting.",
            ));
        }

        let entries: Vec<ExportEntry<'_>> = items
            .iter()
            .map(|item| ExportEntry {
                id: item.note.id,
                text: &item.note.text,
            })
            .collect();
        let encoded_entries =
            serde_json::to_vec(&entries).map_err(|e| AnnaError::new(e.to_string()))?;

        let mut hasher = Sha256::new();
        hasher.update(FINGERPRINT_VERSION);
        hasher.update(&encoded_entries);
        let fingerprint = hasher.finalize().to_vec();

        self.with_export_lock(|| {
            let cutoff = retention_cutoff();
            let active = self.remove_exports_older_than(cutoff)?;
            for folder in active {
                if matches_export(&folder, &fingerprint)?
                    && let Some(name) = folder.file_name().and_then(|n| n.to_str())
                {
                    return Ok(name.to_owned());
                }
            }

            let id = self.next_export_number()?;
            let exports = self.exports_dir();
            let staging = exports.join(format!(".{id}"));
            let destination = exports.join(&id);
            make_private_directory(&staging)?;

            let result = (|| -> Result<()> {
                let mut markdown = ExportMarkdown::header(&id);
                for (index, item) in items.iter().enumerate() {
                    let number = index + 1;
                    let filename = format!("{number}.png");
                    let rendered = annotated_png(&item.note.capture, item.png, number)?;
                    fs::write(staging.join(&filename), rendered)?;
                    markdown.push_str(&ExportMarkdown::entry(
                        item.note,
                        number,
                        &destination.join(&filename),
                    ));
                }

                atomic_write(&staging.join("Review.md"), markdown.as_bytes())?;
                fs::write(staging.join("Fingerprint"), &fingerprint)?;
                fs::rename(&staging, &destination)?;

                Ok(())
            })();

            if result.is_err() {
                let _ = fs::remove_dir_all(&staging);
            }
            result?;

            Ok(id)
        })
    }

    pub fn get(&self, id: &ExportId) -> Result<String> {
        let cutoff = retention_cutoff();
        let folder = self.exports_dir().join(id.as_str());

        let created = match export_date(&folder) {
            Ok(date) => date,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return Err(AnnaError::new(format!("Export not found: {}", id.as_str())));
            }
            Err(error) => return Err(error.into()),
        };

        if created <= cutoff {
            return Err(AnnaError::new(format!("Export expired: {}", id.as_str())));
        }

        match fs::read_to_string(folder.join("Review.md")) {
            Ok(markdown) => Ok(markdown),
            Err(error) if error.kind() == ErrorKind::NotFound => {
                Err(AnnaError::new(format!("Export not found: {}", id.as_str())))
            }
            Err(error) => Err(error.into()),
        }
    }

    pub fn prune_exports(&self) -> Result<()> {
        let cutoff = retention_cutoff();
        self.with_export_lock(|| {
            self.remove_exports_older_than(cutoff)?;

            Ok(())
        })
    }

    fn remove_exports_older_than(&self, cutoff: SystemTime) -> Result<Vec<PathBuf>> {
        let mut active = Vec::new();
        for entry in fs::read_dir(self.exports_dir())? {
            let entry = entry?;
            let path = entry.path();
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };

            let staging = name
                .strip_prefix('.')
                .and_then(|rest| rest.parse::<u64>().ok().map(|n| n.to_string() == rest))
                .unwrap_or(false);
            let valid_id = ExportId::parse(&name).is_some_and(|id| id.as_str() == name);
            if !staging && !valid_id {
                continue;
            }

            let file_type = entry.file_type()?;
            if !file_type.is_dir() || file_type.is_symlink() {
                continue;
            }

            if !staging && export_date(&path)? > cutoff {
                active.push(path);
            } else {
                fs::remove_dir_all(&path)?;
            }
        }

        Ok(active)
    }

    fn next_export_number(&self) -> Result<String> {
        let sequence_path = self.sequence_path();
        let previous = match fs::read_to_string(&sequence_path) {
            Ok(raw) => raw
                .parse::<u64>()
                .ok()
                .filter(|number| number.to_string() == raw)
                .ok_or_else(|| AnnaError::new("The export sequence is invalid."))?,
            Err(error) if error.kind() == ErrorKind::NotFound => 0,
            Err(error) => return Err(error.into()),
        };

        let next = previous
            .checked_add(1)
            .ok_or_else(|| AnnaError::new("The export sequence is exhausted."))?
            .to_string();
        atomic_write(&sequence_path, next.as_bytes())?;

        Ok(next)
    }

    fn with_export_lock<T>(&self, body: impl FnOnce() -> Result<T>) -> Result<T> {
        make_private_directory(&self.exports_dir())?;
        let lock_path = self.root.join("ExportLock");
        let file = open_private_file(&lock_path)?;
        file.lock()?;
        let result = body();
        let _ = file.unlock();

        result
    }
}

fn retention_cutoff() -> SystemTime {
    SystemTime::now()
        .checked_sub(Duration::from_secs(RETENTION_SECONDS))
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

fn export_date(folder: &Path) -> std::io::Result<SystemTime> {
    let metadata = fs::metadata(folder)?;
    metadata.created().or_else(|_| metadata.modified())
}

fn matches_export(folder: &Path, fingerprint: &[u8]) -> Result<bool> {
    let is_numeric = folder
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|s| s.parse::<u64>().ok())
        .is_some();
    if !is_numeric {
        return Ok(false);
    }

    match fs::read(folder.join("Fingerprint")) {
        Ok(existing) => Ok(existing == fingerprint),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn atomic_write(path: &Path, data: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| AnnaError::new("Target path has no parent directory."))?;
    let temp = parent.join(format!(".tmp-{}", Uuid::new_v4().hyphenated()));
    fs::write(&temp, data)?;

    if let Err(error) = fs::rename(&temp, path) {
        let _ = fs::remove_file(&temp);

        return Err(error.into());
    }

    Ok(())
}

fn make_private_directory(path: &Path) -> Result<()> {
    fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }

    Ok(())
}

fn open_private_file(path: &Path) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.create(true).read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }

    options.open(path)
}

fn default_store_root() -> Result<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let home = env::var_os("HOME")
            .ok_or_else(|| AnnaError::new("HOME environment variable is not set."))?;
        let root = PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("Anna");

        Ok(root)
    }

    #[cfg(windows)]
    {
        let base = env::var_os("LOCALAPPDATA")
            .or_else(|| env::var_os("APPDATA"))
            .ok_or_else(|| AnnaError::new("LOCALAPPDATA environment variable is not set."))?;
        let root = PathBuf::from(base).join("Anna");

        Ok(root)
    }

    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let base = env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
            .ok_or_else(|| AnnaError::new("HOME environment variable is not set."))?;

        Ok(base.join("Anna"))
    }
}
