use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LocalMediaInspection {
    pub kind: String, // "video_file" | "bluray_bdmv" | "bluray_iso"
    pub mpv_url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bluray_device: Option<String>,
    pub title: String,
    pub normalized_path: String,
    pub is_smb: bool,
}

const VIDEO_EXTENSIONS: &[&str] = &[
    "mkv", "mp4", "m2ts", "ts", "avi", "mov", "webm", "flv", "wmv", "m4v", "rmvb", "mpg", "mpeg",
    "vob", "strm", "mts", "m2t", "ogm", "3gp", "divx",
];

fn trim_wrapping_quotes(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    loop {
        let stripped = if (s.starts_with('"') && s.ends_with('"') && s.len() >= 2)
            || (s.starts_with('\'') && s.ends_with('\'') && s.len() >= 2)
        {
            s[1..s.len() - 1].trim().to_string()
        } else {
            break;
        };
        s = stripped;
    }
    s
}

pub fn normalize_local_or_smb_path(raw: &str) -> Result<(String, bool), String> {
    let cleaned = trim_wrapping_quotes(raw);
    if cleaned.is_empty() {
        return Err("媒体路径不能为空".to_string());
    }

    let lower = cleaned.to_ascii_lowercase();

    // Handle smb://host/share/path -> \\host\share\path (SMB UNC)
    if lower.starts_with("smb://") {
        let rest = cleaned[6..].trim_start_matches(['/', '\\']);
        if rest.is_empty() {
            return Err("无效的 SMB 路径".to_string());
        }
        let converted = rest.replace('/', "\\");
        let unc = format!("\\\\{converted}");
        return Ok((trim_trailing_sep(&unc), true));
    }

    // Preserve Windows UNC \\host\share\... verbatim (never convert to file:// or strip leading \\)
    if cleaned.starts_with("\\\\") || cleaned.starts_with("//") {
        let rest = cleaned[2..].trim_start_matches(['\\', '/']);
        if rest.is_empty() {
            return Err("无效的 UNC 网络路径".to_string());
        }
        let converted = rest.replace('/', "\\");
        let unc = format!("\\\\{converted}");
        return Ok((trim_trailing_sep(&unc), true));
    }

    // Handle file:// URIs if dragged from Explorer/browser, while preserving drive letters or UNC
    if lower.starts_with("file://") {
        if let Ok(parsed) = url::Url::parse(&cleaned) {
            if let Some(host) = parsed.host_str() {
                if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
                    let path_part = urlencoding::decode(parsed.path())
                        .map(|c| c.into_owned())
                        .unwrap_or_else(|_| parsed.path().to_string());
                    let unc = format!("\\\\{}{}", host, path_part.replace('/', "\\"));
                    return Ok((trim_trailing_sep(&unc), true));
                }
            }
            if let Ok(pb) = parsed.to_file_path() {
                let s = pb.to_string_lossy().to_string();
                return Ok((trim_trailing_sep(&s), s.starts_with("\\\\")));
            }
        }
    }

    #[cfg(windows)]
    let normalized = cleaned.replace('/', "\\");
    #[cfg(not(windows))]
    let normalized = cleaned;

    Ok((trim_trailing_sep(&normalized), false))
}

fn trim_trailing_sep(path: &str) -> String {
    let bytes = path.as_bytes();
    if path.len() <= 3 {
        return path.to_string();
    }
    if bytes.len() == 3 && bytes[1] == b':' && (bytes[2] == b'\\' || bytes[2] == b'/') {
        return path.to_string();
    }
    path.trim_end_matches(['\\', '/']).to_string()
}

fn has_bdmv_markers(bdmv_dir: &Path) -> bool {
    bdmv_dir.join("index.bdmv").is_file()
        || bdmv_dir.join("INDEX.BDMV").is_file()
        || bdmv_dir.join("MovieObject.bdmv").is_file()
        || bdmv_dir.join("PLAYLIST").is_dir()
        || bdmv_dir.join("STREAM").is_dir()
}

fn folder_title(path: &Path) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Blu-ray Disc".to_string())
}

fn file_stem_title(path: &Path) -> String {
    path.file_stem()
        .or_else(|| path.file_name())
        .and_then(|n| n.to_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Local Media".to_string())
}

fn detect_bdmv_disc_root(norm_path: &str) -> Option<String> {
    let p = Path::new(norm_path);

    let direct_bdmv = p.join("BDMV");
    if direct_bdmv.is_dir() && has_bdmv_markers(&direct_bdmv) {
        return Some(norm_path.to_string());
    }

    let mut cur: Option<&Path> = Some(p);
    for depth in 0..=2 {
        let Some(candidate) = cur else {
            break;
        };
        let is_bdmv_name = candidate
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.eq_ignore_ascii_case("BDMV"))
            .unwrap_or(false);
        if is_bdmv_name {
            let leaf_name = p
                .file_name()
                .and_then(|n| n.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            let parent_name = p
                .parent()
                .and_then(|pr| pr.file_name())
                .and_then(|n| n.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            let structural_hint = depth == 0
                || (depth == 1 && (leaf_name == "index.bdmv" || leaf_name == "movieobject.bdmv"))
                || (depth == 2
                    && ((parent_name == "stream" && leaf_name.ends_with(".m2ts"))
                        || (parent_name == "playlist" && leaf_name.ends_with(".mpls"))));
            if has_bdmv_markers(candidate) || structural_hint {
                if let Some(root) = candidate.parent() {
                    let root_str = root.to_string_lossy().to_string();
                    if !root_str.trim().is_empty() {
                        return Some(trim_trailing_sep(&root_str));
                    }
                }
            }
        }
        cur = candidate.parent();
    }

    None
}

pub fn inspect_local_media_path(raw_path: &str) -> Result<LocalMediaInspection, String> {
    let (norm_path, is_smb) = normalize_local_or_smb_path(raw_path)?;
    let path_obj = Path::new(&norm_path);

    let ext = path_obj
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    if ext == "iso" {
        return Ok(LocalMediaInspection {
            kind: "bluray_iso".to_string(),
            mpv_url: "bd://".to_string(),
            bluray_device: Some(norm_path.clone()),
            title: file_stem_title(path_obj),
            normalized_path: norm_path,
            is_smb,
        });
    }

    if let Some(disc_root) = detect_bdmv_disc_root(&norm_path) {
        let root_path = PathBuf::from(&disc_root);
        return Ok(LocalMediaInspection {
            kind: "bluray_bdmv".to_string(),
            mpv_url: "bd://".to_string(),
            bluray_device: Some(disc_root),
            title: folder_title(&root_path),
            normalized_path: norm_path,
            is_smb,
        });
    }

    if VIDEO_EXTENSIONS.contains(&ext.as_str()) || path_obj.is_file() {
        return Ok(LocalMediaInspection {
            kind: "video_file".to_string(),
            mpv_url: norm_path.clone(),
            bluray_device: None,
            title: file_stem_title(path_obj),
            normalized_path: norm_path,
            is_smb,
        });
    }

    if path_obj.is_dir() {
        return Err("所选目录未检测到 BDMV 蓝光原盘结构（缺少 BDMV/index.bdmv 或 PLAYLIST）".to_string());
    }

    Err("不支持的本地媒体路径，请选择视频文件、.iso 镜像或 BDMV 蓝光原盘目录".to_string())
}

pub async fn pick_local_media(mode: &str) -> Result<Option<String>, String> {
    let m = mode.trim().to_ascii_lowercase();
    if m == "folder" || m == "dir" || m == "bdmv" {
        let picked = rfd::AsyncFileDialog::new()
            .set_title("选择 BDMV 蓝光原盘目录")
            .pick_folder()
            .await;
        Ok(picked.map(|h| h.path().to_string_lossy().to_string()))
    } else {
        let picked = rfd::AsyncFileDialog::new()
            .set_title("选择本地视频或蓝光 ISO 镜像")
            .add_filter(
                "Video & Blu-ray ISO",
                &[
                    "mkv", "mp4", "m2ts", "ts", "avi", "mov", "webm", "flv", "wmv", "m4v", "rmvb",
                    "mpg", "mpeg", "vob", "strm", "iso", "bdmv",
                ],
            )
            .pick_file()
            .await;
        Ok(picked.map(|h| h.path().to_string_lossy().to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use uuid::Uuid;

    #[test]
    fn preserves_unc_and_normalizes_smb_scheme() {
        let unc = inspect_local_media_path(r"\\192.168.1.20\Media\Anime\eva_01.mkv").unwrap();
        assert_eq!(unc.kind, "video_file");
        assert_eq!(unc.mpv_url, r"\\192.168.1.20\Media\Anime\eva_01.mkv");
        assert_eq!(unc.bluray_device, None);
        assert!(unc.is_smb);
        assert!(!unc.mpv_url.starts_with("file://"));

        let smb = inspect_local_media_path("smb://nas.local/Movies/Dune.2024.ISO").unwrap();
        assert_eq!(smb.kind, "bluray_iso");
        assert_eq!(smb.mpv_url, "bd://");
        assert_eq!(
            smb.bluray_device.as_deref(),
            Some(r"\\nas.local\Movies\Dune.2024.ISO")
        );
        assert!(smb.is_smb);
        assert_eq!(smb.title, "Dune.2024");
    }

    #[test]
    fn detects_bdmv_tree_from_root_bdmv_index_and_stream_m2ts() {
        let base = std::env::temp_dir().join(format!("nerv_bdmv_{}", Uuid::new_v4().simple()));
        let disc_root = base.join("Evangelion_3_0_1_0");
        let bdmv = disc_root.join("BDMV");
        let stream = bdmv.join("STREAM");
        let playlist = bdmv.join("PLAYLIST");
        fs::create_dir_all(&stream).unwrap();
        fs::create_dir_all(&playlist).unwrap();
        let index_file = bdmv.join("index.bdmv");
        let m2ts_file = stream.join("00001.m2ts");
        let mpls_file = playlist.join("00000.mpls");
        fs::write(&index_file, b"INDX0200").unwrap();
        fs::write(&m2ts_file, b"M2TS").unwrap();
        fs::write(&mpls_file, b"MPLS").unwrap();

        let expected_root = disc_root.to_string_lossy().to_string();

        for input in [
            disc_root.to_string_lossy().to_string(),
            bdmv.to_string_lossy().to_string(),
            index_file.to_string_lossy().to_string(),
            m2ts_file.to_string_lossy().to_string(),
            mpls_file.to_string_lossy().to_string(),
        ] {
            let info = inspect_local_media_path(&input).expect(&input);
            assert_eq!(info.kind, "bluray_bdmv", "input={input}");
            assert_eq!(info.mpv_url, "bd://", "input={input}");
            assert_eq!(
                info.bluray_device.as_deref(),
                Some(expected_root.as_str()),
                "input={input}"
            );
            assert_eq!(info.title, "Evangelion_3_0_1_0", "input={input}");
        }

        let empty_dir = base.join("EmptyFolder");
        fs::create_dir_all(&empty_dir).unwrap();
        assert!(inspect_local_media_path(&empty_dir.to_string_lossy()).is_err());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn detects_local_video_and_rejects_empty_or_invalid() {
        let vid = inspect_local_media_path(r#" "C:/Videos/Show/ep01.mp4" "#).unwrap();
        assert_eq!(vid.kind, "video_file");
        assert_eq!(vid.mpv_url, r"C:\Videos\Show\ep01.mp4");
        assert_eq!(vid.bluray_device, None);
        assert_eq!(vid.title, "ep01");
        assert!(!vid.is_smb);

        assert!(inspect_local_media_path("").is_err());
        assert!(inspect_local_media_path("   ").is_err());
    }
}
