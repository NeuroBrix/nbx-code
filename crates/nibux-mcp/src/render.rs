//! A `tools/call` result as the text the model reads: text blocks as they are, every other block said by name.
use serde_json::Value;

/// The most bytes of one result's text (the tools brick's bound).
const MOST: usize = 30_000;

/// (the text, whether the server said it is an error).
pub(crate) fn result(result: &Value) -> (String, bool) {
    let is_error = result.get("isError").and_then(Value::as_bool).unwrap_or(false);
    let blocks: Vec<String> = result.get("content").and_then(Value::as_array).into_iter().flatten().map(block).collect();
    let text = match (blocks.is_empty(), result.get("structuredContent")) {
        (false, _) => blocks.join("\n"),
        (true, Some(structured)) => structured.to_string(),
        (true, None) => "(the server's result holds no content)".to_string(),
    };
    (bounded(text), is_error)
}

fn block(block: &Value) -> String {
    let text = |key: &str| block.get(key).and_then(Value::as_str).unwrap_or("");
    match text("type") {
        "text" => text("text").to_string(),
        kind @ ("image" | "audio") => format!("[{kind} block: {}, {} bytes of base64 not shown]", text("mimeType"), text("data").len()),
        "resource" => resource(&block["resource"]),
        "resource_link" => format!("[resource link {}: {}]", text("uri"), text("name")),
        "" => "[content block of no type not shown]".to_string(),
        other => format!("[content block of type {other} not shown]"),
    }
}

/// An embedded resource: its address and type, then its text when it has one; a binary one is said, not shown.
fn resource(resource: &Value) -> String {
    let text = |key: &str| resource.get(key).and_then(Value::as_str);
    let head = format!("[resource {}: {}", text("uri").unwrap_or("(no uri)"), text("mimeType").unwrap_or("(no type)"));
    match (text("text"), text("blob")) {
        (Some(body), _) => format!("{head}]\n{body}"),
        (None, Some(blob)) => format!("{head}, {} bytes of base64 not shown]", blob.len()),
        (None, None) => format!("{head}]"),
    }
}

fn bounded(mut text: String) -> String {
    if text.len() <= MOST {
        return text;
    }
    let mut cut = MOST;
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    let dropped = text.len() - cut;
    text.truncate(cut);
    text.push_str(&format!("\n[{dropped} bytes of the server's result cut]"));
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_long_result_is_cut_and_the_cut_said() {
        let (text, _) = result(&json!({"content": [{"type": "text", "text": "x".repeat(MOST + 10)}]}));
        assert!(text.ends_with("\n[10 bytes of the server's result cut]"), "{}", &text[MOST - 5..]);
    }

    #[test]
    fn structured_content_alone_is_shown_and_an_empty_result_said() {
        assert_eq!(result(&json!({"structuredContent": {"a": 1}})).0, "{\"a\":1}");
        assert_eq!(result(&json!({})).0, "(the server's result holds no content)");
    }
}
