//! The agent's models as the person reads them: one line per record, from the fields the hub's schema gives.
use crate::AgentModel;

/// One line: the slug, then the family, the parameters (in billions), the container's size, the context, the tool
/// dialect, vision and the licence; a field the hub left null is left out.
pub fn line(model: &AgentModel) -> String {
    let mut fields = vec![format!("family {}", crate::plain(&model.family))];
    if let Some(count) = model.parameters {
        fields.push(format!("parameters {:.1}B", count as f64 / 1e9));
    }
    fields.push(format!("size {:.1} GB", model.container_bytes as f64 / 1e9));
    fields.push(format!("context {}", model.context_tokens));
    fields.push(format!("tools {}", crate::plain(&model.tool_dialect)));
    fields.push(format!("vision {}", if model.vision { "yes" } else { "no" }));
    if let Some(license) = &model.license {
        fields.push(format!("licence {}", crate::plain(license)));
    }
    format!("{}  {}", crate::plain(&model.slug), fields.join(", "))
}
