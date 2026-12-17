use super::*;
use crate::blender_live::SourceState;
use crate::blender_live::objects::{Action as Put, Location};

pub(super) enum Step {
    Start,
    Put { source: Uuid },
}

impl Step {
    pub(super) fn limit(&self) -> Duration {
        Duration::from_secs(12)
    }

    pub(super) fn late(&self) -> &'static str {
        match self {
            Step::Start => "The preview did not start in time. The viewer's window may be minimized: ask the user to open it.",
            Step::Put { .. } => "The object was not placed in time. Check with livemesh_status before retrying.",
        }
    }
}

fn chosen_port(arguments: &Value) -> Result<Option<u16>, String> {
    match &arguments["port"] {
        Value::Null => Ok(None),
        value => value
            .as_u64()
            .and_then(|port| u16::try_from(port).ok())
            .filter(|port| *port >= 1024)
            .map(Some)
            .ok_or_else(|| "port must be a whole number from 1024 to 65535.".into()),
    }
}

impl App {
    fn mcp_live_source(&self, id: Uuid) -> Option<Value> {
        let live = &self.blender_live;
        let source = live.snapshot.as_ref()?.sources.iter().find(|s| s.id == id)?;
        let state = live.state(id);
        let shown = live.placements.get(&id).filter(|_| !source.rigged());
        let place = match (source.rigged(), shown.map(|p| p.location)) {
            _ if state == SourceState::Hidden => json!("hidden"),
            _ if state == SourceState::Removed => json!("removed"),
            (true, _) => json!("avatar"),
            (false, Some(Location::World)) => json!("world"),
            (false, Some(Location::Attachment(point))) => {
                json!(self.world.avatar_lib.attach_names.get(&point))
            }
            (false, Some(Location::Detached)) => json!("detached"),
            (false, None) => Value::Null,
        };
        Some(json!({
            "source_id": id,
            "name": source.name,
            "rigged": source.rigged(),
            "linked_to": source.link.map(|link| link.parent),
            "triangles": source.scene.models.iter().map(|m| m.triangles()).sum::<usize>(),
            "shown_at": place,
            "object_id": live.instances.get(&(id, 0)).filter(|_| !source.rigged()),
            "size_m": shown.map(|p| (p.size * p.scale).to_array()),
        }))
    }

    pub(super) fn mcp_live_status(&self) -> Value {
        let live = &self.blender_live;
        let (connected, link_error) = live.link();
        let sources = live.snapshot.iter().flat_map(|s| &s.sources);
        let warnings = live.snapshot.iter().flat_map(|s| &s.warnings);
        json!({
            "preview_on": live.running(),
            "port": live.port,
            "blender_connected": connected,
            "revision": live.snapshot.as_ref().map(|s| s.revision),
            "revision_shown": live.revision,
            "seconds_since_update": live.received_at.map(|at| at.elapsed().as_secs()),
            "triangles_shown": live.triangles,
            "error": live.error.clone().or(link_error),
            "objects": sources.filter_map(|s| self.mcp_live_source(s.id)).collect::<Vec<_>>(),
            "warnings": warnings.map(|w| json!({ "name": w.name, "reason": w.reason })).collect::<Vec<_>>(),
        })
    }

    pub(super) fn mcp_live_preview(&mut self, arguments: &Value) -> Result<Next, String> {
        let on = arguments["on"].as_bool().ok_or("on must be true or false.")?;
        let port = chosen_port(arguments)?;
        if !on {
            if self.blender_live.running() {
                self.blender_live.stop();
            }
            return Ok(Next::Done(Ok(json!({ "preview_on": false }))));
        }
        if self.blender_live.running() {
            if port.is_some_and(|port| port != self.blender_live.port) {
                return Err("The preview is already on at another port: turn it off first.".into());
            }
            return Ok(Next::Done(Ok(self.mcp_live_status())));
        }
        if let Some(port) = port {
            self.blender_live.port = port;
        }
        self.blender_live.error = None;
        self.blender_live.start_requested = true;
        Ok(Next::Enter(Stage::Live(Step::Start)))
    }

    pub(super) fn mcp_live_place(&mut self, arguments: &Value) -> Result<Next, String> {
        let source = required_id(arguments, "source_id")?;
        let live = &self.blender_live;
        let known = live.snapshot.iter().flat_map(|s| &s.sources).find(|s| s.id == source);
        let known = known.ok_or("Blender is not sending that object. Use livemesh_status to see the ones it sends.")?;
        if known.rigged() {
            return Err(format!(
                "{} is rigged: it follows the avatar and has no place of its own.",
                known.name
            ));
        }
        let point = text(arguments, "point")?;
        let put = match text(arguments, "action")? {
            "rez" => Put::Rez,
            "drop" => Put::Drop,
            "detach" => Put::Detach,
            "attach" if point.is_empty() => return Err("point is missing.".into()),
            "attach" => Put::Attach(self.mcp_point(point)?),
            _ => return Err("action must be rez, drop, detach or attach.".into()),
        };
        let source = live.linked_root(source);
        if live.object_action.is_some() || !live.placements.contains_key(&source) {
            return Err("The preview is still preparing that object: try again in a second.".into());
        }
        self.blender_live.object_action = Some((source, put));
        Ok(Next::Enter(Stage::Live(Step::Put { source })))
    }

    pub(super) fn mcp_live_step(&mut self, step: Step) -> Next {
        let live = &self.blender_live;
        match step {
            Step::Start if live.start_requested => Next::Wait(Stage::Live(Step::Start)),
            Step::Start if live.running() => Next::Done(Ok(self.mcp_live_status())),
            Step::Start => {
                let reason = live.error.clone().unwrap_or_else(|| "it was turned off again".into());
                Next::Done(Err(format!(
                    "The preview did not start: {reason}. Another program may be using the port."
                )))
            }
            Step::Put { source } if live.object_action.is_some() || live.revision.is_none() => {
                if !live.running() {
                    return Next::Done(Err("The preview was turned off.".into()));
                }
                Next::Wait(Stage::Live(Step::Put { source }))
            }
            Step::Put { source } => Next::Done(
                self.mcp_live_source(source)
                    .ok_or_else(|| "Blender stopped sending that object.".into()),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_port_is_whole_and_not_a_system_one() {
        assert_eq!(chosen_port(&json!({})), Ok(None));
        assert_eq!(chosen_port(&json!({ "port": 17656 })), Ok(Some(17656)));
        for bad in [json!(80), json!(70000), json!(-1), json!(17656.5), json!("17656")] {
            assert!(chosen_port(&json!({ "port": bad })).is_err());
        }
    }
}
