use std::path::PathBuf;

/// Application paths per docs/SPEC.md
pub struct Paths {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub runtime_dir: PathBuf,
}

impl Paths {
    /// Create paths from XDG environment variables
    pub fn new() -> Result<Self, std::env::VarError> {
        let config_dir = std::env::var("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| {
                dirs_next_home().join(".config")
            });
        
        let data_dir = std::env::var("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| {
                dirs_next_home().join(".local/share")
            });
        
        let cache_dir = std::env::var("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| {
                dirs_next_home().join(".cache")
            });
        
        let runtime_dir = std::env::var("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| {
                PathBuf::from("/tmp")
            });

        Ok(Self {
            config_dir: config_dir.join("sirius-os-audio"),
            data_dir: data_dir.join("sirius-os-audio"),
            cache_dir: cache_dir.join("sirius-os-audio"),
            runtime_dir,
        })
    }

    /// Database path
    pub fn database_path(&self) -> PathBuf {
        self.data_dir.join("library.db")
    }

    /// Socket path
    pub fn socket_path(&self) -> PathBuf {
        self.runtime_dir.join("sirius-audio.sock")
    }

    /// Art cache directory
    pub fn art_cache_dir(&self) -> PathBuf {
        self.data_dir.join("art")
    }
}

fn dirs_next_home() -> PathBuf {
    std::env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/tmp"))
}