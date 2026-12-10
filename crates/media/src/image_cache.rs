use std::future::Future;
use std::path::{Component, Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::error::Error;
use crate::ugc_image_files::is_windows_reserved_name;

pub struct ImageCache {
    cache_dir: PathBuf,
}

impl ImageCache {
    pub fn new(cache_dir: PathBuf) -> Result<Self, Error> {
        std::fs::create_dir_all(&cache_dir)?;
        Ok(Self { cache_dir })
    }

    pub async fn get_image_with_fetch<F, Fut, B>(
        &self,
        file_id: &str,
        version: &str,
        fetch_image: F,
    ) -> Result<String, Error>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<B, Error>>,
        B: AsRef<[u8]>,
    {
        let file_id = safe_cache_component(file_id);
        let version = safe_cache_component(version);
        let dir = self.cache_dir.join(file_id);
        let file_path = dir.join(format!("{version}.png"));

        if file_path.exists() {
            if let Ok(meta) = std::fs::metadata(&file_path) {
                if meta.len() > 0 {
                    let marker = dir.join(".touch");
                    let _ = std::fs::write(&marker, b"");
                    let _ = std::fs::remove_file(&marker);
                    return Ok(file_path.to_string_lossy().into_owned());
                }
            }
        }

        if dir.exists() {
            let _ = std::fs::remove_dir_all(&dir);
        }
        std::fs::create_dir_all(&dir)?;

        let bytes = fetch_image().await?;
        validate_image_bytes(bytes.as_ref())?;
        std::fs::write(&file_path, bytes.as_ref())?;

        self.clean_cache_if_needed();

        Ok(file_path.to_string_lossy().into_owned())
    }

    pub async fn save_image_to_file_with_fetch<F, Fut, B>(
        &self,
        path: &str,
        fetch_image: F,
    ) -> Result<(), Error>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<B, Error>>,
        B: AsRef<[u8]>,
    {
        let bytes = fetch_image().await?;
        if let Some(parent) = Path::new(path).parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, bytes.as_ref())?;
        Ok(())
    }

    fn clean_cache_if_needed(&self) {
        let entries = match std::fs::read_dir(&self.cache_dir) {
            Ok(e) => e,
            Err(_) => return,
        };

        let mut dirs: Vec<(PathBuf, std::time::SystemTime)> = entries
            .flatten()
            .filter(|e| e.file_type().map(|ft| ft.is_dir()).unwrap_or(false))
            .filter_map(|e| {
                let mtime = e.metadata().ok()?.modified().ok()?;
                Some((e.path(), mtime))
            })
            .collect();

        if dirs.len() <= 1100 {
            return;
        }

        dirs.sort_by_key(|entry| std::cmp::Reverse(entry.1));

        for (path, _) in dirs.iter().skip(1000) {
            let _ = std::fs::remove_dir_all(path);
        }
    }
}

fn validate_image_bytes(bytes: &[u8]) -> Result<(), Error> {
    match vrcx_0_core::image_sniff::sniff_image_mime(bytes) {
        Some(_) => Ok(()),
        None => Err(Error::Custom("invalid image data".into())),
    }
}

fn safe_cache_component(value: &str) -> String {
    if is_safe_path_component(value) {
        return value.to_string();
    }

    let digest = Sha256::digest(value.as_bytes());
    format!("h-{}", hex::encode(digest))
}

fn is_safe_path_component(value: &str) -> bool {
    if value.is_empty() || value == "." || value == ".." {
        return false;
    }

    if value.ends_with(' ') || value.ends_with('.') {
        return false;
    }

    if value.chars().any(|ch| {
        ch.is_control() || matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
    }) {
        return false;
    }

    if is_windows_reserved_name(value) {
        return false;
    }

    let mut components = Path::new(value).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(component)), None) => component == std::ffi::OsStr::new(value),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMALL_PNG: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F,
        0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00,
        0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49,
        0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];

    struct TestDir {
        path: PathBuf,
    }

    impl TestDir {
        fn new(name: &str) -> Self {
            let nonce = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path =
                std::env::temp_dir().join(format!("vrcx-0-{name}-{}-{nonce}", std::process::id()));
            std::fs::create_dir_all(&path).unwrap();
            Self { path }
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn get_image_writes_and_reuses_daily_avatar_cache() -> Result<(), Error> {
        let dir = TestDir::new("image-cache-daily");
        let cache = ImageCache::new(dir.path.join("ImageCache"))?;

        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();

        let first = runtime.block_on(
            cache.get_image_with_fetch("avatar-file", "1", || async { Ok(SMALL_PNG.to_vec()) }),
        )?;

        assert_eq!(std::fs::read(&first)?, SMALL_PNG);

        drop(cache);
        drop(runtime);
        let cache = ImageCache::new(dir.path.join("ImageCache"))?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let second =
            runtime.block_on(cache.get_image_with_fetch("avatar-file", "1", || async {
                Err::<Vec<u8>, _>(Error::Custom("unexpected cache miss".into()))
            }))?;
        assert_eq!(second, first);
        assert_eq!(std::fs::read(&second)?, SMALL_PNG);
        Ok(())
    }

    #[test]
    fn invalid_fetch_is_not_persisted_as_an_image() -> Result<(), Error> {
        let dir = TestDir::new("image-cache-invalid-fetch");
        let cache_root = dir.path.join("ImageCache");
        let cache = ImageCache::new(cache_root.clone())?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();

        let result = runtime.block_on(cache.get_image_with_fetch("avatar-file", "1", || async {
            Ok(b"<html>upstream error</html>".to_vec())
        }));

        assert!(result.is_err());
        assert!(!cache_root.join("avatar-file").join("1.png").exists());

        let recovered =
            runtime.block_on(
                cache.get_image_with_fetch("avatar-file", "1", || async { Ok(SMALL_PNG.to_vec()) }),
            )?;
        assert_eq!(std::fs::read(recovered)?, SMALL_PNG);
        Ok(())
    }
}
