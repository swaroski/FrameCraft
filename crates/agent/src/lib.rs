//! Skills, storyboards and an optional language model crew.
pub mod board;
pub mod crew;
pub mod llm;
pub mod skills;

pub use board::{Beat, Board, Brief};
pub use crew::{Crew, Limits, State};
pub use skills::{Apply, Registry, Skill};

#[cfg(test)]
mod tests {
    use super::*;
    use anthropic::{transport::mock::MockHttpClient, types::beta::messages::BetaMessage};
    use serde_json::json;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn storyboards_come_from_the_brief() {
        let r = Registry::builtin();
        assert!(r.problems.is_empty(), "{:?}", r.problems);
        let b = Brief { prompt: "Create a 20 second video about honey bees. Bees visit two million flowers for one jar. They dance to share directions.".into(), duration: Some(20.0), aspect_ratio: Some("9:16".into()), ..Default::default() };
        let p = board::plan(&b, r).unwrap();
        assert_eq!(p.title, "Honey bees");
        let t = vf_media::tools::tempdir(&std::env::temp_dir()).unwrap();
        let l = board::assemble(t.0.clone(), &b, &p, r).unwrap();
        assert_eq!(l.raw["output"]["height"], 1920);
        assert!(l.raw["scenes"].as_array().unwrap().len() >= 3);
        assert_eq!(p, board::plan(&b, r).unwrap(), "plans must be repeatable");
        assert!(board::plan(&Brief::default(), r).is_err());
    }
    #[test]
    fn claude_edits_are_checked_before_use() {
        let api = MockHttpClient::new();
        let edits = json!({"note": "Larger title.", "edits": [
            {"op": "set", "path": "scenes.a.layers.t.size", "value": "150"},
            {"op": "set", "path": "scenes.a.layers.t.nonsense", "value": "1"},
            {"op": "insert", "path": "scenes.a.layers", "value": "{\"id\":\"x\",\"type\":\"command\",\"run\":[\"rm\"]}"}]});
        api.push_message_stream(BetaMessage::mock(edits.to_string()));
        let m = llm::Claude { client: api.client(), config: Default::default() };
        let t = vf_media::tools::tempdir(&std::env::temp_dir()).unwrap();
        let mut l = vf_core::Loaded::new(t.0.clone(), json!({"scenes": [{"id": "a", "duration": 2, "layers": [{"id": "t", "type": "text", "text": "Hi"}]}]})).unwrap();
        l.save().unwrap();
        let c = Crew { model: Some(&m), limits: Default::default(), log: &vf_media::quiet, cancel: &AtomicBool::new(false) };
        let (n, _) = c.direct(&mut l, "make the title bigger", None, false).unwrap();
        assert_eq!((n.applied, n.rejected.len(), &l.raw["scenes"][0]["layers"][0]["size"]), (1, 2, &json!(150)));
        let q = api.last_request().json();
        assert_eq!(q["model"], llm::DEFAULT_MODEL);
        assert_eq!(q["output_config"]["format"]["schema"]["additionalProperties"], false);
        assert_eq!(q["fallbacks"], "default");
        assert!(State::load(&t.0).unwrap().usage.len() == 1);
        // A spent budget stops further requests.
        let c = Crew { limits: Limits { cost: 0.0, ..Default::default() }, ..c };
        assert!(c.direct(&mut l, "again", None, false).unwrap_err().to_string().contains("cost limit"));
    }
    #[test]
    fn roles_follow_the_material() {
        let ids = |t: &str| crew::cast("refine", t).iter().map(|r| r.id.as_str()).collect::<Vec<_>>();
        assert!(ids(r#"{"type":"chart"}"#).contains(&"data") && !ids("{}").contains(&"data"));
        assert!(crew::roles().len() >= 15);
        let r = crew::reference(Some(&["text"]));
        assert!(r.contains("lineHeight") && r.contains("Motion") && !r.contains("type \"world\""));
    }
}
