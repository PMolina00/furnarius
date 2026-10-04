pub mod bounds;
pub mod handlers;
pub mod model;

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use tokio::sync::RwLock;
use tracing::{info, warn};

use crate::arch::HostArch;
use crate::error::AppError;
use crate::templates::model::{GameTemplate, ResolvedTemplateView};

#[derive(Clone)]
pub struct TemplateManager {
    templates: Arc<RwLock<HashMap<String, GameTemplate>>>,
    dir_path: String,
}

impl TemplateManager {
    /// Initializes the template manager from the designated templates directory.
    pub async fn init(dir_path: &str) -> Result<Self, AppError> {
        let manager = Self {
            templates: Arc::new(RwLock::new(HashMap::new())),
            dir_path: dir_path.to_string(),
        };

        manager.ensure_templates_dir().await?;
        manager.reload().await?;

        Ok(manager)
    }

    /// Ensures the templates directory exists and seeds default templates if empty.
    async fn ensure_templates_dir(&self) -> Result<(), AppError> {
        let path = Path::new(&self.dir_path);
        if !path.exists() {
            tokio::fs::create_dir_all(path).await?;
        }

        let mut entries = tokio::fs::read_dir(path).await?;
        let has_files = entries.next_entry().await?.is_some();

        if !has_files {
            info!("No templates found. Seeding initial game templates (Minecraft & Valheim)...");
            self.seed_defaults().await?;
        }

        Ok(())
    }

    /// Seeds built-in reference templates.
    async fn seed_defaults(&self) -> Result<(), AppError> {
        let minecraft_yaml = include_str!("../../templates/minecraft-paper.yaml");
        let valheim_yaml = include_str!("../../templates/valheim.yaml");

        let mc_path = Path::new(&self.dir_path).join("minecraft-paper.yaml");
        let valheim_path = Path::new(&self.dir_path).join("valheim.yaml");

        tokio::fs::write(mc_path, minecraft_yaml).await?;
        tokio::fs::write(valheim_path, valheim_yaml).await?;

        Ok(())
    }

    /// Scans the directory and reloads all YAML and JSON templates into memory.
    pub async fn reload(&self) -> Result<(), AppError> {
        let mut loaded = HashMap::new();
        let mut entries = tokio::fs::read_dir(&self.dir_path).await?;

        while let Some(entry) = entries.next_entry().await? {
            let path = entry.path();
            if let Some(ext) = path.extension().and_then(|s| s.to_str()) {
                if ext == "yaml" || ext == "yml" || ext == "json" {
                    match tokio::fs::read_to_string(&path).await {
                        Ok(content) => {
                            let template_res: Result<GameTemplate, _> = if ext == "json" {
                                serde_json::from_str(&content)
                                    .map_err(|e| AppError::BadRequest(e.to_string()))
                            } else {
                                GameTemplate::from_yaml(&content).map_err(AppError::Template)
                            };

                            match template_res {
                                Ok(template) => {
                                    info!(id = %template.id, name = %template.name, "Loaded game template");
                                    loaded.insert(template.id.clone(), template);
                                }
                                Err(err) => {
                                    warn!(path = ?path, error = %err, "Failed to parse template file");
                                }
                            }
                        }
                        Err(err) => {
                            warn!(path = ?path, error = %err, "Failed to read template file");
                        }
                    }
                }
            }
        }

        let mut lock = self.templates.write().await;
        *lock = loaded;
        info!(count = lock.len(), "Game templates loaded into memory");

        Ok(())
    }

    /// Retrieves all loaded templates.
    pub async fn list(&self) -> Vec<GameTemplate> {
        let lock = self.templates.read().await;
        lock.values().cloned().collect()
    }

    /// Retrieves a single template by ID.
    pub async fn get(&self, id: &str) -> Option<GameTemplate> {
        let lock = self.templates.read().await;
        lock.get(id).cloned()
    }

    /// Resolves the optimal Docker configuration and emulation layer for a template on the given host architecture.
    pub async fn resolve_for_host(
        &self,
        id: &str,
        host_arch: HostArch,
    ) -> Result<ResolvedTemplateView, AppError> {
        let template = self
            .get(id)
            .await
            .ok_or_else(|| AppError::NotFound(format!("Template '{id}' not found")))?;

        let requires_emu = host_arch.requires_x86_emulation()
            && template.architecture_native == "x86_64"
            && template
                .emulation
                .as_ref()
                .map(|e| e.required_on_arm64)
                .unwrap_or(false);

        let active_docker_image = if host_arch == HostArch::Aarch64 {
            template
                .images
                .arm64
                .clone()
                .unwrap_or_else(|| template.images.amd64.clone())
        } else {
            template.images.amd64.clone()
        };

        let emulation_layer = if requires_emu {
            template
                .emulation
                .as_ref()
                .map(|e| e.layer.clone())
                .or_else(|| Some("fex-emu".to_string()))
        } else {
            None
        };

        let tso_weakened = if requires_emu {
            template
                .emulation
                .as_ref()
                .map(|e| !e.tso_enabled)
                .unwrap_or(true)
        } else {
            false
        };

        Ok(ResolvedTemplateView {
            template,
            active_docker_image,
            is_emulated: requires_emu,
            emulation_layer,
            tso_weakened,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_minecraft_yaml() {
        let yaml_str = include_str!("../../templates/minecraft-paper.yaml");
        let template = GameTemplate::from_yaml(yaml_str).unwrap();

        assert_eq!(template.id, "minecraft-paper");
        assert_eq!(template.architecture_native, "universal");
        assert_eq!(template.ports.len(), 1);
        assert_eq!(template.ports[0].port, 25565);
    }

    #[test]
    fn test_parse_valheim_yaml() {
        let yaml_str = include_str!("../../templates/valheim.yaml");
        let template = GameTemplate::from_yaml(yaml_str).unwrap();

        assert_eq!(template.id, "valheim");
        assert_eq!(template.architecture_native, "x86_64");
        assert!(template.emulation.as_ref().unwrap().required_on_arm64);
        assert_eq!(template.emulation.as_ref().unwrap().layer, "fex-emu");
    }

    #[tokio::test]
    async fn test_valheim_resolution_across_architectures() {
        let yaml_str = include_str!("../../templates/valheim.yaml");
        let template = GameTemplate::from_yaml(yaml_str).unwrap();

        let manager = TemplateManager {
            templates: Arc::new(RwLock::new(HashMap::from([(
                template.id.clone(),
                template,
            )]))),
            dir_path: "templates".to_string(),
        };

        // On x86_64: Native, no emulation, TSO not weakened
        let x86_res = manager
            .resolve_for_host("valheim", HostArch::X86_64)
            .await
            .unwrap();
        assert!(!x86_res.is_emulated);
        assert!(x86_res.emulation_layer.is_none());
        assert!(!x86_res.tso_weakened);

        // On aarch64 (ARM64): Emulation enabled via FEX-Emu, TSO weakened
        let arm_res = manager
            .resolve_for_host("valheim", HostArch::Aarch64)
            .await
            .unwrap();
        assert!(arm_res.is_emulated);
        assert_eq!(arm_res.emulation_layer.as_deref(), Some("fex-emu"));
        assert!(arm_res.tso_weakened);
    }

    /// A complete template that differs only in its id and the capabilities it requests.
    fn template_requesting(id: &str, capability: &str) -> String {
        format!(
            "id: {id}
name: Capability test
description: Requests {capability}
images:
  amd64: example/test-game:1.0
ports:
  - port: 27015
    protocol: udp
    description: game
security:
  extra_capabilities: [{capability}]
"
        )
    }

    #[tokio::test]
    async fn template_requesting_a_forbidden_capability_is_skipped_without_affecting_others() {
        let dir = crate::server::test_support::TestDir::new();
        let path = |name: &str| dir.path().join(name);
        // Writing the shipped templates first keeps the directory non-empty, so seeding cannot mask the result.
        std::fs::write(
            path("minecraft-paper.yaml"),
            include_str!("../../templates/minecraft-paper.yaml"),
        )
        .unwrap();
        std::fs::write(
            path("valheim.yaml"),
            include_str!("../../templates/valheim.yaml"),
        )
        .unwrap();
        std::fs::write(
            path("bad.yaml"),
            template_requesting("bad-caps", "SYS_ADMIN"),
        )
        .unwrap();
        std::fs::write(
            path("allowed.yaml"),
            template_requesting("allowed-caps", "NET_BIND_SERVICE"),
        )
        .unwrap();

        let manager = TemplateManager::init(dir.path().to_str().unwrap())
            .await
            .unwrap();

        assert!(manager.get("bad-caps").await.is_none());
        assert!(manager.get("minecraft-paper").await.is_some());
        assert!(manager.get("valheim").await.is_some());
        let allowed = manager.get("allowed-caps").await.unwrap();
        assert_eq!(
            allowed.security.extra_capabilities,
            vec![crate::templates::model::ExtraCapability::NetBindService]
        );
        assert_eq!(manager.list().await.len(), 3);
    }

    #[tokio::test]
    async fn malformed_and_yaml_1_1_boolean_templates_are_skipped_but_shipped_ones_load() {
        let dir = crate::server::test_support::TestDir::new();
        let path = |name: &str| dir.path().join(name);
        std::fs::write(
            path("minecraft-paper.yaml"),
            include_str!("../../templates/minecraft-paper.yaml"),
        )
        .unwrap();
        std::fs::write(
            path("valheim.yaml"),
            include_str!("../../templates/valheim.yaml"),
        )
        .unwrap();
        std::fs::write(path("broken.yaml"), "id: [unclosed").unwrap();
        std::fs::write(
            path("yes.yaml"),
            "id: yes-bool
name: n
description: d
images:
  amd64: example/x:1
environment:
  X:
    default: a
    description: b
    required: yes
",
        )
        .unwrap();

        let manager = TemplateManager::init(dir.path().to_str().unwrap())
            .await
            .unwrap();

        let mut ids: Vec<String> = manager.list().await.into_iter().map(|t| t.id).collect();
        ids.sort();
        assert_eq!(ids, ["minecraft-paper", "valheim"]);
    }
}
