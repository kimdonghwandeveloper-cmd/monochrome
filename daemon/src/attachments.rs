//! 이미지 입력 검증·보관과 CLI 메시지 구성. 모든 파일은 데몬 데이터 폴더 아래에 둔다.
use base64::{Engine, engine::general_purpose::STANDARD};
use monochrome_shared::*;
use std::io::Read;
use std::path::{Path, PathBuf};

/// 기존 지시와 같은 실행 통로를 사용하는 텍스트·이미지 묶음.
#[derive(Clone)]
pub struct AgentPrompt {
    pub text: String,
    pub images: Vec<StoredImage>,
}
impl From<String> for AgentPrompt {
    /// 기존 텍스트 지시는 첨부 없는 메시지로 변환한다.
    fn from(text: String) -> Self {
        Self {
            text,
            images: vec![],
        }
    }
}

/// 입력을 먼저 모두 검증한 뒤 서버가 만든 불투명 id로만 파일을 저장한다.
pub fn store(root: &Path, input: Vec<ImageInput>) -> Result<Vec<StoredImage>, String> {
    if input.len() > 3 {
        return Err("이미지는 최대 3개까지 첨부할 수 있습니다".into());
    }
    let mut decoded = vec![];
    let mut total = 0;
    for image in input {
        if image.name.is_empty() || image.name.len() > 512 || image.data_base64.len() > 2_800_000 {
            return Err("이미지 이름 또는 크기를 확인하세요".into());
        }
        let bytes = STANDARD
            .decode(&image.data_base64)
            .map_err(|_| "이미지 인코딩이 올바르지 않습니다")?;
        total += bytes.len();
        if bytes.len() > 2 * 1024 * 1024 || total > 4 * 1024 * 1024 {
            return Err("이미지는 개당 2 MiB, 합계 4 MiB 이하여야 합니다".into());
        }
        if crate::repository::icon_format(&bytes) != Some(image.mime.as_str()) {
            return Err("PNG·JPEG·WebP 이미지의 파일 형식과 내용을 확인하세요".into());
        }
        decoded.push((image, bytes));
    }
    let dir = root.join("attachments");
    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let mut stored = vec![];
    for (image, bytes) in decoded {
        let result = (|| {
            let item = StoredImage {
                id: crate::server::new_token().map_err(|error| error.to_string())?,
                name: image.name,
                mime: image.mime,
            };
            let target = path(root, &item)?;
            if let Err(error) = std::fs::write(&target, bytes) {
                let _ = std::fs::remove_file(target);
                return Err(error.to_string());
            }
            Ok::<_, String>(item)
        })();
        match result {
            Ok(item) => stored.push(item),
            Err(error) => {
                remove(root, &stored);
                return Err(error);
            }
        }
    }
    Ok(stored)
}

/// 사용자 파일명은 경로에 사용하지 않고 서버 id만 허용한다.
pub fn path(root: &Path, image: &StoredImage) -> Result<PathBuf, String> {
    if image.id.len() != 64 || !image.id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("잘못된 이미지 식별자입니다".into());
    }
    Ok(root.join("attachments").join(&image.id))
}

/// 전송이 수락되지 않은 요청의 첨부 파일만 정리한다.
pub fn remove(root: &Path, images: &[StoredImage]) {
    for image in images {
        if let Ok(path) = path(root, image) {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// 저장된 이미지를 검증해 CLI 전송용 base64로 읽는다.
pub fn load(root: &Path, images: &[StoredImage]) -> Result<Vec<ImageInput>, String> {
    if images.len() > 3 {
        return Err("첨부 이미지 개수가 잘못되었습니다".into());
    }
    let mut total = 0;
    images
        .iter()
        .map(|image| {
            let mut bytes = vec![];
            std::fs::File::open(path(root, image)?)
                .and_then(|file| file.take(2 * 1024 * 1024 + 1).read_to_end(&mut bytes))
                .map_err(|_| "첨부 이미지를 읽을 수 없습니다. 다시 첨부해주세요")?;
            total += bytes.len();
            if bytes.len() > 2 * 1024 * 1024
                || total > 4 * 1024 * 1024
                || crate::repository::icon_format(&bytes) != Some(image.mime.as_str())
            {
                return Err("저장된 이미지 형식이 변경되었습니다".into());
            }
            Ok(ImageInput {
                name: image.name.clone(),
                mime: image.mime.clone(),
                data_base64: STANDARD.encode(bytes),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    /// 실제 PNG 바이트를 가진 입력을 준비한다.
    fn image() -> ImageInput {
        ImageInput { name: "../한글.png".into(), mime: "image/png".into(), data_base64: "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jL1kAAAAASUVORK5CYII=".into() }
    }
    /// MIME·바이트·용량·개수 검증을 거친 파일만 D 드라이브에 저장한다.
    #[test]
    fn image_validation_storage_and_cleanup() {
        let root = crate::test_support::temp_dir("attachments");
        let input = image();
        let saved = store(&root, vec![input.clone()]).unwrap();
        assert_eq!(load(&root, &saved).unwrap(), vec![input.clone()]);
        assert_eq!(
            path(&root, &saved[0]).unwrap().parent().unwrap(),
            root.join("attachments")
        );
        assert!(!root.join("한글.png").exists());
        remove(&root, &saved);
        assert!(load(&root, &saved).is_err());
        let mut bad = input.clone();
        bad.mime = "image/jpeg".into();
        assert!(store(&root, vec![input.clone(), bad]).is_err());
        assert_eq!(
            std::fs::read_dir(root.join("attachments")).unwrap().count(),
            0
        );
        assert!(store(&root, vec![input.clone(); 4]).is_err());
        let mut bad = input.clone();
        bad.data_base64 = "invalid".into();
        assert!(store(&root, vec![bad]).is_err());
        let mut large = input.clone();
        large.data_base64 = STANDARD.encode(vec![0u8; 2 * 1024 * 1024 + 1]);
        assert!(store(&root, vec![large]).is_err());
        let mut bad = saved[0].clone();
        bad.id = "../outside".into();
        assert!(path(&root, &bad).is_err());
    }

    /// 연결 삭제는 해당 에이전트의 첨부만 지우고 다른 연결의 이미지를 유지한다.
    #[tokio::test]
    async fn agent_deletion_removes_its_attachments_only() {
        let root = crate::test_support::temp_dir("attachment-deletion");
        let conn = crate::db::open(&root.join("test.db")).unwrap();
        let config = AgentConfig {
            kind: AgentKind::Claude,
            name: "첨부 검증".into(),
            settings: AgentSettings {
                cwd: root.display().to_string(),
                ..Default::default()
            },
            command: vec![],
        };
        let mut saved = vec![];
        for id in ["one", "two"] {
            let agent = crate::repository::save(&conn, id, &config, true).unwrap();
            let session = crate::repository::session(&conn, &agent).unwrap().0;
            let images = store(&root, vec![image()]).unwrap();
            crate::repository::record(
                &conn,
                &AgentEvent {
                    agent_id: id.into(),
                    session_id: session,
                    at_ms: 1,
                    body: AgentEventBody::Attachments {
                        images: images.clone(),
                    },
                },
            )
            .unwrap();
            saved.push(images);
        }
        let (_shutdown, rx) = tokio::sync::watch::channel(false);
        let manager = crate::agents::Manager::new(
            std::sync::Arc::new(std::sync::Mutex::new(conn)),
            root.clone(),
            rx,
        );
        manager
            .request(Request::DeleteAgent {
                agent_id: "one".into(),
            })
            .await
            .unwrap();
        assert!(load(&root, &saved[0]).is_err());
        assert_eq!(load(&root, &saved[1]).unwrap(), vec![image()]);
    }
}
