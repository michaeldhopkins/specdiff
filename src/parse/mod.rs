pub mod attributes;
pub mod engine;
pub mod handlers;
pub mod masking;
pub mod params;
pub mod registry;
pub mod shared;

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum SpecKind {
    Group,
    Spec,
    SharedInclusion,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ParamInfo {
    pub case_count: usize,
    pub labels: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SpecNode {
    pub name: String,
    pub kind: SpecKind,
    pub children: Vec<SpecNode>,
    pub line: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parameterized: Option<ParamInfo>,
    #[serde(skip_serializing_if = "is_false", default)]
    pub name_is_dynamic: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SpecTree {
    pub file_path: String,
    pub framework: String,
    pub root: Vec<SpecNode>,
}

impl SpecNode {
    pub fn group(name: impl Into<String>, line: usize, children: Vec<SpecNode>) -> Self {
        Self {
            name: name.into(),
            kind: SpecKind::Group,
            children,
            line,
            parameterized: None,
            name_is_dynamic: false,
        }
    }

    pub fn spec(name: impl Into<String>, line: usize) -> Self {
        Self {
            name: name.into(),
            kind: SpecKind::Spec,
            children: vec![],
            line,
            parameterized: None,
            name_is_dynamic: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_is_dynamic_is_serialized_only_when_set() {
        let mut node = SpecNode::spec("x", 1);
        let plain = serde_json::to_value(&node).expect("json");
        assert!(plain.get("name_is_dynamic").is_none());
        node.name_is_dynamic = true;
        let dynamic = serde_json::to_value(&node).expect("json");
        assert_eq!(dynamic.get("name_is_dynamic"), Some(&serde_json::Value::Bool(true)));
    }
}
