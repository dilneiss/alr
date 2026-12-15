//! Turn an arbitrary `state` payload into the text a semantic model should read.
//!
//! A JEV state is often a JSON envelope with a context object and a text value. The
//! message the decision is about is a leaf field; embedding the whole envelope
//! instead makes the query describe the *application* rather than the request.
//! This was measured, not assumed: encoding the envelope reduced Choice accuracy
//! from 53.0% to 27.2% on `dev` (see `docs/reports/v4-semantic-ablation.md`).
//!
//! The rules are structural, not domain-specific: look for a message-like key at
//! any depth, then fall back to concatenating the string leaves. No vocabulary
//! of expected answers is involved.

use serde_json::Value;

/// Keys that carry the actual request text, most specific first.
// i18n-exempt:start: Portuguese JSON field names are accepted input aliases
const MESSAGE_KEYS: [&str; 14] = [
    "texto",
    "mensagem",
    "mensagem_cliente",
    "texto_cliente",
    "message",
    "customer_message",
    "body",
    "descricao",
    "descrição",
    "assunto",
    "subject",
    "query",
    "utterance",
    "input",
];
// i18n-exempt:end

pub fn semantic_query_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.trim().to_string(),
        Value::Object(map) => {
            if let Some(found) = find_by_key(map, 0) {
                return found;
            }
            join_leaves(value)
        }
        Value::Array(items) => {
            let mut parts = Vec::new();
            for item in items {
                let text = semantic_query_text(item);
                if !text.is_empty() {
                    parts.push(text);
                }
            }
            parts.join(" ")
        }
        _ => String::new(),
    }
}

fn find_by_key(map: &serde_json::Map<String, Value>, depth: usize) -> Option<String> {
    if depth > 4 {
        return None;
    }
    for key in MESSAGE_KEYS {
        if let Some(Value::String(s)) = map.get(key) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    for value in map.values() {
        if let Value::Object(inner) = value {
            if let Some(found) = find_by_key(inner, depth + 1) {
                return Some(found);
            }
        }
    }
    None
}

fn join_leaves(value: &Value) -> String {
    let mut parts = Vec::new();
    collect_leaves(value, &mut parts, 0);
    parts.join(". ")
}

fn collect_leaves(value: &Value, out: &mut Vec<String>, depth: usize) {
    if depth > 4 {
        return;
    }
    match value {
        Value::String(s) => {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                out.push(trimmed.to_string());
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_leaves(item, out, depth + 1);
            }
        }
        Value::Object(map) => {
            for (_, v) in map {
                collect_leaves(v, out, depth + 1);
            }
        }
        _ => {}
    }
}

// i18n-exempt:start: Portuguese JSON states and customer requests are test fixtures
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn plain_string_is_returned_unchanged() {
        assert_eq!(
            semantic_query_text(&json!("  refund please ")),
            "refund please"
        );
    }

    #[test]
    fn nested_message_field_wins_over_context() {
        let state = json!({
            "contexto": {"produto": "app de produtividade", "ferramentas": "divisor, cronometro"},
            "texto": "rachar 230 entre 4"
        });
        assert_eq!(semantic_query_text(&state), "rachar 230 entre 4");
    }

    #[test]
    fn message_key_inside_context_is_found() {
        let state = json!({
            "contexto": {"mensagem": "meu pedido chegou quebrado", "canal": "chat"}
        });
        assert_eq!(semantic_query_text(&state), "meu pedido chegou quebrado");
    }

    #[test]
    fn falls_back_to_concatenated_leaves() {
        let state = json!({"a": "primeiro", "b": ["segundo", "terceiro"]});
        let text = semantic_query_text(&state);
        assert!(text.contains("primeiro"));
        assert!(text.contains("segundo"));
        assert!(text.contains("terceiro"));
    }
}
// i18n-exempt:end
