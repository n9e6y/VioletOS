//! What is kept across restarts, in `/data/morse/`: `settings` and `progress`, two small text files.
use std::{collections::BTreeMap, fs, io, path::{Path, PathBuf}};

use crate::{koch::Progress, timing::WPM, tone::PITCH};

pub const DIR: &str = "/data/morse";
pub const MESSAGE: usize = 120;

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub wpm: u32,
    pub pitch: u32,
    pub paddles: bool,
    pub tab: usize,
    pub message: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self { wpm: 15, pitch: 600, paddles: false, tab: 0, message: "CQ CQ DE VIOLET".into() }
    }
}

impl Settings {
    fn write(&self) -> String {
        // (the message is one line: the keyboard has no return)
        format!(
            "wpm {}\npitch {}\npaddles {}\ntab {}\nmessage {}\n",
            self.wpm, self.pitch, u8::from(self.paddles), self.tab, self.message.replace('\n', " ")
        )
    }

    /// A line that is missing or makes no sense leaves its default.
    fn read(text: &str) -> Self {
        let mut s = Self::default();
        let lines: BTreeMap<&str, &str> = text.lines().filter_map(|l| l.split_once(' ')).collect();
        let number = |key: &str| lines.get(key).and_then(|v| v.parse::<u32>().ok());
        s.wpm = number("wpm").filter(|v| WPM.contains(v)).unwrap_or(s.wpm);
        s.pitch = number("pitch").filter(|v| PITCH.contains(v)).unwrap_or(s.pitch);
        s.paddles = number("paddles") == Some(1);
        s.tab = number("tab").filter(|v| *v < 3).unwrap_or(0) as usize;
        if let Some(m) = lines.get("message") {
            s.message = m.chars().take(MESSAGE).collect();
        }
        s
    }
}

pub struct Store(PathBuf);

impl Store {
    pub fn new(dir: impl AsRef<Path>) -> Self {
        Self(dir.as_ref().to_path_buf())
    }

    /// Written beside the old file and then put in its place, so a power cut leaves one of the two whole.
    fn save(&self, name: &str, text: &str) -> io::Result<()> {
        fs::create_dir_all(&self.0)?;
        let new = self.0.join(format!("{name}.new"));
        fs::write(&new, text)?;
        fs::rename(new, self.0.join(name))
    }

    pub fn settings(&self) -> Settings {
        fs::read_to_string(self.0.join("settings")).map_or_else(|_| Settings::default(), |t| Settings::read(&t))
    }

    pub fn save_settings(&self, s: &Settings) -> io::Result<()> {
        self.save("settings", &s.write())
    }

    /// A file that cannot be read as progress is set aside, not written over.
    pub fn progress(&self) -> Progress {
        let path = self.0.join("progress");
        let Ok(bytes) = fs::read(&path) else { return Progress::default() };
        std::str::from_utf8(&bytes).ok().and_then(Progress::read).unwrap_or_else(|| {
            let _ = fs::rename(&path, self.0.join("progress.bad"));
            Progress::default()
        })
    }

    pub fn save_progress(&self, p: &Progress) -> io::Result<()> {
        self.save("progress", &p.write())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(name: &str) -> Store {
        let dir = std::env::temp_dir().join(format!("morse-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        Store::new(dir)
    }

    #[test]
    fn settings_and_progress_come_back() {
        let s = store("back");
        assert_eq!((s.settings(), s.progress()), (Settings::default(), Progress::default()));
        let settings = Settings { wpm: 22, pitch: 700, paddles: true, tab: 2, message: "HELLO  WORLD ".into() };
        let mut progress = Progress::default();
        progress.answer('K', 'M');
        s.save_settings(&settings).unwrap();
        s.save_progress(&progress).unwrap();
        assert_eq!((s.settings(), s.progress()), (settings, progress));
        fs::remove_dir_all(&s.0).unwrap();
    }

    #[test]
    fn a_damaged_file_is_set_aside() {
        let s = store("damaged");
        fs::create_dir_all(&s.0).unwrap();
        fs::write(s.0.join("progress"), b"koch 1\nlevel 9\n\xff").unwrap();
        assert_eq!(s.progress(), Progress::default());
        assert!(s.0.join("progress.bad").exists() && !s.0.join("progress").exists());
        fs::remove_dir_all(&s.0).unwrap();
    }

    #[test]
    fn settings_out_of_range_keep_their_defaults() {
        let s = Settings::read("wpm 90\npitch x\ntab 7\nmessage \n");
        assert_eq!(s, Settings { message: String::new(), ..Settings::default() });
    }
}
