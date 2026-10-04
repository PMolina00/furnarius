use serde_json::{Map, Value};

use crate::templates::model::GameTemplate;

/// Environment as shown in API responses: every value the template does not declare as non-secret becomes `null`.
///
/// Masking happens only on the way out: the database row and the container keep the real values. The loaded
/// template is the source of truth (not what was stored), so servers deployed before a variable was marked
/// `secret` are covered too. Without a template we cannot tell which values are secret, so all are hidden.
/// `null` rather than a placeholder string keeps the value and its length undisclosed and cannot be mistaken
/// for a real value.
pub(crate) fn mask_secret_environment(
    environment: Value,
    template: Option<&GameTemplate>,
) -> Value {
    let Value::Object(stored) = environment else {
        return Value::Object(Map::new());
    };
    let masked = stored
        .into_iter()
        .map(|(key, value)| {
            let is_public = template
                .and_then(|template| template.environment.get(&key))
                .is_some_and(|variable| !variable.secret);
            (key, if is_public { value } else { Value::Null })
        })
        .collect();
    Value::Object(masked)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn valheim() -> GameTemplate {
        GameTemplate::from_yaml(include_str!("../../templates/valheim.yaml")).unwrap()
    }

    #[test]
    fn secret_variable_is_null_and_public_ones_are_unchanged() {
        let masked = mask_secret_environment(
            json!({"SERVER_NAME": "x", "SERVER_PASS": "hunter22", "PUID": "1000"}),
            Some(&valheim()),
        );
        assert_eq!(
            masked,
            json!({"SERVER_NAME": "x", "SERVER_PASS": null, "PUID": "1000"})
        );
    }

    #[test]
    fn key_the_template_does_not_declare_is_null() {
        let masked = mask_secret_environment(json!({"LEGACY_TOKEN": "abc"}), Some(&valheim()));
        assert_eq!(masked, json!({"LEGACY_TOKEN": null}));
    }

    #[test]
    fn missing_template_masks_every_value_and_keeps_the_keys() {
        let masked = mask_secret_environment(json!({"SERVER_NAME": "x", "PUID": "1000"}), None);
        assert_eq!(masked, json!({"SERVER_NAME": null, "PUID": null}));
    }

    #[test]
    fn stored_null_or_non_object_becomes_an_empty_object() {
        for stored in [json!(null), json!("text"), json!(["a"]), json!(7)] {
            assert_eq!(mask_secret_environment(stored, Some(&valheim())), json!({}));
        }
    }

    #[test]
    fn empty_secret_value_is_still_null() {
        let masked = mask_secret_environment(json!({"SERVER_PASS": ""}), Some(&valheim()));
        assert_eq!(masked, json!({"SERVER_PASS": null}));
    }
}
