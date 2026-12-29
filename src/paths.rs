use std::path::PathBuf;

#[derive(Clone)]
pub struct Paths {
    pub config_dir: PathBuf,
    pub config_file: PathBuf,
    pub data_dir: PathBuf,
    pub state_dir: PathBuf,
    #[allow(dead_code)]
    pub cache_dir: PathBuf,
    pub models_dir: PathBuf,
    pub model_search_dirs: Vec<PathBuf>,
    pub assets_dir: PathBuf,
    pub lock_file: PathBuf,
    pub recording_status_file: PathBuf,
    pub audio_level_file: PathBuf,
    pub recovery_result_file: PathBuf,
    pub recovery_requested_file: PathBuf,
    pub mic_zero_volume_file: PathBuf,
}

impl Paths {
    pub fn new() -> anyhow::Result<Self> {
        let proj_dirs =
            directories::ProjectDirs::from("com.github.aljazceru", "aljazceru", "whisper-talk")
                .ok_or_else(|| anyhow::anyhow!("Failed to get project directories"))?;

        let home = dirs::home_dir().ok_or_else(|| anyhow::anyhow!("Home directory not found"))?;

        let config_dir = proj_dirs.config_dir().to_path_buf();
        let data_dir = proj_dirs.data_dir().to_path_buf();
        let state_dir = proj_dirs
            .state_dir()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| data_dir.join("state"));
        let cache_dir = proj_dirs.cache_dir().to_path_buf();

        std::fs::create_dir_all(&config_dir)?;
        std::fs::create_dir_all(&data_dir)?;
        std::fs::create_dir_all(&state_dir)?;

        let models_dir = home.join(".local/share/whisper");

        let model_search_dirs = vec![
            home.join(".cache/whispercpp"),
            home.join(".local/share/whisper"),
            home.join(".local/share/pywhispercpp/models"),
            PathBuf::from("./models"),
        ];

        Ok(Self {
            config_dir: config_dir.clone(),
            config_file: config_dir.join("config.json"),
            models_dir,
            model_search_dirs,
            assets_dir: Self::find_assets_dir(),
            lock_file: state_dir.join("lock"),
            recording_status_file: state_dir.join("recording_status"),
            audio_level_file: state_dir.join("audio_level"),
            recovery_result_file: state_dir.join("recovery_result"),
            recovery_requested_file: state_dir.join("recovery_requested"),
            mic_zero_volume_file: state_dir.join("mic_zero_volume"),
            data_dir,
            state_dir,
            cache_dir,
        })
    }

    fn find_assets_dir() -> PathBuf {
        if let Ok(root) = std::env::var("WHISPER_TALK_ROOT") {
            let dir = PathBuf::from(root).join("share").join("assets");
            if dir.exists() {
                return dir;
            }
        }

        PathBuf::from("./share/assets")
    }
}

impl Paths {
    /// Isolated directory tree for tests. Does not touch the real XDG home.
    pub fn isolated(root: &std::path::Path) -> Self {
        let config_dir = root.join("config");
        let data_dir = root.join("data");
        let state_dir = root.join("state");
        let cache_dir = root.join("cache");
        let models_dir = root.join("models");
        let assets_dir = root.join("assets");
        let _ = std::fs::create_dir_all(&config_dir);
        let _ = std::fs::create_dir_all(&data_dir);
        let _ = std::fs::create_dir_all(&state_dir);
        let _ = std::fs::create_dir_all(&cache_dir);
        let _ = std::fs::create_dir_all(&models_dir);
        let _ = std::fs::create_dir_all(&assets_dir);

        Self {
            config_file: config_dir.join("config.json"),
            lock_file: state_dir.join("lock"),
            recording_status_file: state_dir.join("recording_status"),
            audio_level_file: state_dir.join("audio_level"),
            recovery_result_file: state_dir.join("recovery_result"),
            recovery_requested_file: state_dir.join("recovery_requested"),
            mic_zero_volume_file: state_dir.join("mic_zero_volume"),
            model_search_dirs: vec![models_dir.clone()],
            config_dir,
            data_dir,
            state_dir,
            cache_dir,
            models_dir,
            assets_dir,
        }
    }
}

impl Default for Paths {
    fn default() -> Self {
        Self::new().expect("Failed to initialize paths")
    }
}
