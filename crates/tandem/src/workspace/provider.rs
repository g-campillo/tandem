use super::*;
use gpui_kit::component::input::{DefinitionProvider, Rope};
use lsp_types::{GotoDefinitionResponse, LocationLink};
use std::cell::Cell;
use std::rc::Rc;
use tandem_lsp::{LanguageManager, position_params};

/// What an empty Go to Definition says, as Go to Type Definition does.
const NO_DEFINITION: &str = "No definition found.";

#[derive(Clone)]
pub struct Provider {
    pub manager: LanguageManager,
    pub file: PathBuf,
    pub instance: String,
    /// The workspace's `Development::definition_asked`.
    pub asked: Rc<Cell<bool>>,
    /// Where a failed Go to Definition is reported.
    pub workspace: WeakEntity<Workspace>,
}

/// What a definition lookup says beside the places it gives the editor.
enum DefinitionReport {
    /// Nothing to say: places were found, the answer was stale, or the ⌘-hover underline
    /// asked.
    Nothing,
    /// The user asked with Go to Definition and the server found none.
    NotFound,
    /// The user asked with Go to Definition and the lookup failed.
    Failed(anyhow::Error),
}

/// What a definition lookup gives the editor, and what to report: the places found; none
/// for a stale answer (`Ok(None)`: the code changed) or a failure; and, only when the user
/// asked with Go to Definition (`asked`), never for the ⌘-hover underline, that none was
/// found or that the lookup failed.
fn definition_outcome<T>(reply: Result<Option<Vec<T>>>, asked: bool) -> (Vec<T>, DefinitionReport) {
    match reply {
        Ok(Some(places)) if places.is_empty() && asked => (places, DefinitionReport::NotFound),
        Ok(Some(places)) => (places, DefinitionReport::Nothing),
        Ok(None) => (Vec::new(), DefinitionReport::Nothing),
        Err(error) if asked => (Vec::new(), DefinitionReport::Failed(error)),
        Err(_) => (Vec::new(), DefinitionReport::Nothing),
    }
}

/// The places of a definition answer, as links.
fn links(response: GotoDefinitionResponse) -> Vec<LocationLink> {
    match response {
        GotoDefinitionResponse::Link(links) => links,
        other => {
            let locations = match other {
                GotoDefinitionResponse::Scalar(location) => vec![location],
                GotoDefinitionResponse::Array(locations) => locations,
                _ => unreachable!(),
            };
            locations
                .into_iter()
                .map(|location| LocationLink {
                    origin_selection_range: None,
                    target_uri: location.uri,
                    target_range: location.range,
                    target_selection_range: location.range,
                })
                .collect()
        }
    }
}

impl DefinitionProvider for Provider {
    fn definitions(
        &self,
        text: &Rope,
        offset: usize,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Vec<LocationLink>>> {
        let asked = self.asked.replace(false);
        let (manager, file, instance) = (
            self.manager.clone(),
            self.file.clone(),
            self.instance.clone(),
        );
        let text = text.to_string();
        let lookup: Task<Result<Option<Vec<LocationLink>>>> = cx.background_spawn(async move {
            let params = position_params(&text, offset)?;
            let reply = manager
                .request("textDocument/definition", &file, &instance, &text, params)
                .await?;
            if !manager.is_current(&reply.stamp) {
                return Ok(None);
            }
            if reply.value.is_null() {
                return Ok(Some(Vec::new()));
            }
            Ok(Some(links(serde_json::from_value(reply.value)?)))
        });
        let workspace = self.workspace.clone();
        cx.spawn(async move |cx| {
            let (places, report) = definition_outcome(lookup.await, asked);
            let _ = workspace.update(cx, |workspace, cx| match report {
                DefinitionReport::Nothing => {}
                DefinitionReport::NotFound => workspace.message(NO_DEFINITION, false, cx),
                DefinitionReport::Failed(error) => {
                    workspace.fail(&failures::find_failed("definition"), error, cx)
                }
            });
            Ok(places)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{DefinitionReport, definition_outcome};
    use anyhow::anyhow;

    #[test]
    fn a_failed_go_to_definition_is_reported() {
        let (places, report) = definition_outcome::<u8>(Err(anyhow!("server stopped")), true);
        assert!(places.is_empty());
        let DefinitionReport::Failed(error) = report else {
            panic!("the failure is reported");
        };
        assert_eq!(error.to_string(), "server stopped");
    }

    #[test]
    fn a_failed_hover_lookup_says_nothing() {
        let (places, report) = definition_outcome::<u8>(Err(anyhow!("server stopped")), false);
        assert!(places.is_empty());
        assert!(matches!(report, DefinitionReport::Nothing));
    }

    #[test]
    fn a_stale_answer_gives_nothing_and_says_nothing() {
        let (places, report) = definition_outcome::<u8>(Ok(None), true);
        assert!(places.is_empty());
        assert!(matches!(report, DefinitionReport::Nothing));
    }

    #[test]
    fn an_empty_go_to_definition_says_none_was_found() {
        let (places, report) = definition_outcome(Ok(Some(Vec::<u8>::new())), true);
        assert!(places.is_empty());
        assert!(matches!(report, DefinitionReport::NotFound));
        let (places, report) = definition_outcome(Ok(Some(Vec::<u8>::new())), false);
        assert!(places.is_empty());
        assert!(matches!(report, DefinitionReport::Nothing));
    }

    #[test]
    fn found_places_go_to_the_editor() {
        let (places, report) = definition_outcome(Ok(Some(vec![1u8, 2])), true);
        assert_eq!(places, vec![1, 2]);
        assert!(matches!(report, DefinitionReport::Nothing));
    }
}
