//! Pulsanti dedicati al programma in primo piano.
//!
//! Ogni profilo riguarda un programma ed è diviso in contesti: Inventor ne ha
//! uno per ambiente (parte, schizzo, assieme…), gli altri programmi uno solo.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::OnceLock;

pub const INVENTOR_EXE: &str = "inventor.exe";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    /// Nome del file eseguibile in minuscolo: identifica il profilo.
    pub exe: String,
    pub contexts: Vec<Context>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Context {
    pub id: String,
    pub name: String,
    pub buttons: Vec<Button>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Button {
    pub label: String,
    /// Chiave in `ui/icons.json`.
    #[serde(default)]
    pub icon: String,
    pub action: ButtonAction,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ButtonAction {
    /// Scorciatoia da tastiera, per esempio "Ctrl+Shift+S" o "Ctrl+K Ctrl+C".
    Keys { keys: String },
    Inventor(CommandRef),
}

/// Un comando di Inventor.
///
/// Autodesk non garantisce che i nomi interni restino uguali tra le versioni:
/// i pulsanti predefiniti indicano più nomi possibili e, come ultima risorsa,
/// il nome visibile. Quale valga si scopre interrogando l'Inventor installato.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CommandRef {
    pub commands: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
}

/// Un comando presente nell'Inventor installato.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Command {
    pub id: String,
    pub name: String,
}

impl CommandRef {
    /// Trova il comando nell'elenco completo di Inventor.
    pub fn resolve<'a>(&self, all: &'a [Command]) -> Option<&'a str> {
        let exact = self.commands.iter().find_map(|c| all.iter().find(|a| a.id.eq_ignore_ascii_case(c)));
        let by_words = || {
            let wanted: Vec<_> = self.commands.iter().map(|c| words(c)).collect();
            all.iter().find(|a| wanted.contains(&words(&a.id)))
        };
        let by_name = || {
            // Lo stesso nome visibile esiste in più ambienti: conta anche il prefisso.
            let prefixes: Vec<_> = self.commands.iter().filter_map(|c| words_in_order(c).into_iter().next()).collect();
            self.names.iter().find_map(|name| {
                all.iter().find(|a| {
                    clean(&a.name) == clean(name)
                        && words_in_order(&a.id).first().is_some_and(|p| prefixes.contains(p))
                })
            })
        };
        exact.or_else(by_words).or_else(by_name).map(|c| c.id.as_str())
    }
}

/// "SketchCenterPointCircleCmd" → ["sketch", "center", "point", "circle"]
fn words_in_order(id: &str) -> Vec<String> {
    let mut result: Vec<String> = Vec::new();
    for c in id.chars() {
        match result.last_mut() {
            Some(word) if !c.is_uppercase() => word.push(c),
            _ => result.push(c.to_lowercase().collect()),
        }
    }
    // Alcune famiglie di nomi usano "Partx" al posto di "Part".
    if let Some(first) = result.first_mut() {
        if let Some(short) = first.strip_suffix('x') {
            *first = short.to_owned();
        }
    }
    result.retain(|w| w != "cmd");
    result
}

fn words(id: &str) -> Vec<String> {
    let mut words = words_in_order(id);
    words.sort();
    words
}

fn clean(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Il contesto in base a ciò che Inventor dichiara. `environment` unisce il
/// nome interno dell'ambiente attivo e il tipo dell'oggetto in modifica.
pub fn inventor_context(environment: &str, document_type: Option<i32>, sub_type: &str) -> Option<&'static str> {
    const SHEET_METAL: &str = "9C464203-9BAE-11D3-8BAD-0060B0CE6BB4";
    let environment = environment.to_lowercase();
    if environment.contains("sketch3d") || environment.contains("3dsketch") {
        return Some("sketch3d");
    }
    if environment.contains("sketch") {
        return Some("sketch");
    }
    // Valori di DocumentTypeEnum.
    match document_type {
        Some(12290) if sub_type.to_uppercase().contains(SHEET_METAL) => Some("sheetmetal"),
        Some(12290) => Some("part"),
        Some(12291) => Some("assembly"),
        Some(12292) => Some("drawing"),
        Some(12293) => Some("presentation"),
        Some(_) => None,
        None => Some("none"),
    }
}

/// Il disegno vettoriale di un'icona (24×24, solo contorno).
pub fn icon_path(key: &str) -> Option<&'static str> {
    static ICONS: OnceLock<BTreeMap<String, String>> = OnceLock::new();
    ICONS
        .get_or_init(|| serde_json::from_str(include_str!("../ui/icons.json")).expect("icons.json"))
        .get(key)
        .map(String::as_str)
}

/// Ciò che si può chiedere a Inventor.
#[derive(Debug, Clone)]
pub enum Task {
    Command(CommandRef),
    /// Orienta il modello: un valore di ViewOrientationTypeEnum.
    View(i32),
    /// Inquadra tutto il modello.
    Fit,
}

/// Una vista del modello. Sono fisse, per trovarle senza guardare.
pub struct View {
    pub id: &'static str,
    pub label: &'static str,
    pub icon: &'static str,
    pub contexts: &'static [&'static str],
    pub task: Task,
}

pub fn views() -> &'static [View] {
    static VIEWS: OnceLock<Vec<View>> = OnceLock::new();
    VIEWS.get_or_init(|| {
        let look_at = CommandRef {
            commands: vec!["AppLookAtCmd".into()],
            names: ["Guarda", "Guarda verso", "Look At", "View Face"].map(Into::into).to_vec(),
        };
        let view = |id, label, icon, task| View {
            id,
            label,
            icon,
            contexts: &["part", "sheetmetal", "sketch", "sketch3d", "assembly", "presentation"],
            task,
        };
        vec![
            view("view/iso", "Isometrica", "view-iso", Task::View(10759)),
            view("view/front", "Frontale", "view-front", Task::View(10764)),
            view("view/top", "Dall'alto", "view-top", Task::View(10754)),
            view("view/right", "Destra", "view-right", Task::View(10755)),
            view("view/face", "Faccia", "view-face", Task::Command(look_at)),
            view("view/fit", "Tutto", "zoom", Task::Fit),
        ]
    })
}

pub fn find_view(id: &str) -> Option<&'static View> {
    views().iter().find(|v| v.id == id)
}

/// Il pulsante indicato dall'identificativo prodotto da [`button_id`].
pub fn find_button<'a>(profiles: &'a [Profile], id: &str) -> Option<&'a Button> {
    let mut parts = id.split('/');
    let (exe, context, index) = (parts.next()?, parts.next()?, parts.next()?.parse::<usize>().ok()?);
    let profile = profiles.iter().find(|p| p.exe == exe)?;
    profile.contexts.iter().find(|c| c.id == context)?.buttons.get(index)
}

pub fn button_id(profile: &Profile, context: &Context, index: usize) -> String {
    format!("{}/{}/{index}", profile.exe, context.id)
}

/// Profilo iniziale per un programma scelto dall'utente.
pub fn keyboard_profile(name: &str, exe: &str) -> Profile {
    let key = |label: &str, icon: &str, keys: &str| Button {
        label: label.into(),
        icon: icon.into(),
        action: ButtonAction::Keys { keys: keys.into() },
    };
    Profile {
        name: name.into(),
        exe: exe.to_lowercase(),
        contexts: vec![Context {
            id: "main".into(),
            name: String::new(),
            buttons: vec![
                key("Salva", "save", "Ctrl+S"),
                key("Annulla", "undo", "Ctrl+Z"),
                key("Ripeti", "redo", "Ctrl+Y"),
                key("Copia", "copy", "Ctrl+C"),
                key("Incolla", "paste", "Ctrl+V"),
                key("Trova", "find", "Ctrl+F"),
                key("Stampa", "print", "Ctrl+P"),
            ],
        }],
    }
}

pub fn inventor_profile() -> Profile {
    type Row = (&'static str, &'static str, &'static [&'static str], &'static [&'static str]);
    let context = |id: &str, name: &str, rows: &[Row]| Context {
        id: id.into(),
        name: name.into(),
        buttons: rows
            .iter()
            .map(|(label, icon, commands, names)| Button {
                label: (*label).into(),
                icon: (*icon).into(),
                action: ButtonAction::Inventor(CommandRef {
                    commands: commands.iter().map(|s| s.to_string()).collect(),
                    names: names.iter().map(|s| s.to_string()).collect(),
                }),
            })
            .collect(),
    };
    const NEW_SKETCH: Row = (
        "Nuovo schizzo",
        "sketch",
        &["PartNewSketchCmd", "PartSketchCmd", "Part2DSketchCmd", "Sketch2DCmd", "SketchNewCmd", "AppNewSketchCmd"],
        &["Avvia schizzo 2D", "Crea schizzo 2D", "Schizzo 2D", "Start 2D Sketch", "Create 2D Sketch", "2D Sketch"],
    );
    const PARAMETERS: Row =
        ("Parametri", "parameters", &["AppParametersCmd", "PartParametersCmd", "ParametersCmd"], &["Parametri", "Parameters"]);
    const PLANE: Row = (
        "Piano",
        "plane",
        &["PartWorkPlaneCmd", "AppWorkPlaneCmd", "WorkPlaneCmd"],
        &["Piano", "Piano di lavoro", "Plane", "Work Plane"],
    );
    const HOLE: Row = ("Foro", "hole", &["PartHoleCmd"], &["Foro", "Hole"]);
    const EXTRUDE: Row = ("Estrudi", "extrude", &["PartExtrudeCmd"], &["Estrusione", "Estrudi", "Extrude"]);
    const SAVE: Row = ("Salva", "save", &["AppFileSaveCmd"], &["Salva", "Save"]);
    const HOME: Row =
        ("Vista iniziale", "home", &["AppIsometricViewCmd", "AppViewHomeCmd", "AppHomeViewCmd"], &["Vista iniziale", "Home View"]);
    const ZOOM: Row = ("Zoom tutto", "zoom", &["AppZoomAllCmd"], &["Zoom tutto", "Zoom All"]);
    const FINISH: Row = (
        "Fine schizzo",
        "check",
        &["FinishSketchCmd", "SketchFinishCmd", "AppFinishSketchCmd"],
        &["Termina schizzo", "Fine schizzo", "Finish Sketch"],
    );

    Profile {
        name: "Inventor".into(),
        exe: INVENTOR_EXE.into(),
        contexts: vec![
            context(
                "none",
                "Nessun documento",
                &[
                    ("Nuovo", "new", &["AppFileNewCmd"], &["Nuovo", "New"]),
                    ("Apri", "open", &["AppFileOpenCmd"], &["Apri", "Open"]),
                ],
            ),
            context(
                "part",
                "Parte",
                &[
                    NEW_SKETCH,
                    EXTRUDE,
                    ("Rivoluzione", "revolve", &["PartRevolveCmd"], &["Rivoluzione", "Revolve"]),
                    HOLE,
                    ("Raccordo", "fillet", &["PartFilletCmd"], &["Raccordo", "Fillet"]),
                    ("Smusso", "chamfer", &["PartChamferCmd"], &["Smusso", "Chamfer"]),
                    ("Svuotamento", "shell", &["PartShellCmd"], &["Svuotamento", "Guscio", "Shell"]),
                    ("Sweep", "sweep", &["PartSweepCmd"], &["Sweep"]),
                    ("Loft", "loft", &["PartLoftCmd"], &["Loft"]),
                    ("Nervatura", "rib", &["PartRibCmd"], &["Nervatura", "Rib"]),
                    ("Filettatura", "thread", &["PartThreadCmd"], &["Filettatura", "Filetto", "Thread"]),
                    (
                        "Serie rettangolare",
                        "pattern",
                        &["PartRectangularPatternCmd"],
                        &["Serie rettangolare", "Rettangolare", "Rectangular Pattern", "Rectangular"],
                    ),
                    (
                        "Serie circolare",
                        "pattern-circular",
                        &["PartCircularPatternCmd"],
                        &["Serie circolare", "Circolare", "Circular Pattern", "Circular"],
                    ),
                    ("Specchio", "mirror", &["PartMirrorCmd", "PartMirrorFeatureCmd"], &["Specchio", "Specchia", "Mirror"]),
                    PLANE,
                    PARAMETERS,
                    HOME,
                    SAVE,
                ],
            ),
            context(
                "sheetmetal",
                "Lamiera",
                &[
                    NEW_SKETCH,
                    ("Faccia", "sheet", &["SheetMetalFaceCmd"], &["Faccia", "Face"]),
                    ("Flangia", "sheet", &["SheetMetalFlangeCmd"], &["Flangia", "Flange"]),
                    (
                        "Flangia a contorno",
                        "sheet",
                        &["SheetMetalContourFlangeCmd"],
                        &["Flangia contorno", "Flangia a contorno", "Contour Flange"],
                    ),
                    ("Piega", "fillet", &["SheetMetalBendCmd"], &["Piega", "Bend"]),
                    ("Taglio", "cut", &["SheetMetalCutCmd"], &["Taglio", "Taglia", "Cut"]),
                    HOLE,
                    (
                        "Modello piatto",
                        "plane",
                        &["SheetMetalFlatPatternCmd", "SheetMetalCreateFlatPatternCmd", "PartFlatPatternCmd"],
                        &["Crea modello piatto", "Vai a modello piatto", "Create Flat Pattern", "Go to Flat Pattern"],
                    ),
                    PLANE,
                    PARAMETERS,
                    HOME,
                    SAVE,
                ],
            ),
            context(
                "sketch",
                "Schizzo",
                &[
                    ("Linea", "line", &["SketchLineCmd"], &["Linea", "Line"]),
                    (
                        "Cerchio",
                        "circle",
                        &["SketchCenterPointCircleCmd", "SketchCircleCmd"],
                        &["Cerchio", "Cerchio per punto centrale", "Center Point Circle", "Circle"],
                    ),
                    (
                        "Rettangolo",
                        "rect",
                        &["SketchTwoPointRectangleCmd", "SketchRectangleCmd"],
                        &["Rettangolo", "Rettangolo per due punti", "Two Point Rectangle", "Rectangle"],
                    ),
                    (
                        "Arco",
                        "arc",
                        &["SketchThreePointArcCmd", "SketchArcCmd"],
                        &["Arco", "Arco per tre punti", "Three Point Arc", "Arc"],
                    ),
                    (
                        "Quota",
                        "dimension",
                        &["SketchGeneralDimensionCmd", "SketchDimensionCmd"],
                        &["Quota", "Quota generale", "Dimension", "General Dimension"],
                    ),
                    ("Taglia", "trim", &["SketchTrimCmd"], &["Taglia", "Trim"]),
                    ("Estendi", "extend", &["SketchExtendCmd"], &["Estendi", "Extend"]),
                    ("Offset", "offset", &["SketchOffsetCmd"], &["Offset"]),
                    ("Specchio", "mirror", &["SketchMirrorCmd"], &["Specchio", "Specchia", "Mirror"]),
                    ("Raccordo", "fillet", &["SketchFilletCmd"], &["Raccordo", "Fillet"]),
                    (
                        "Proietta geometria",
                        "project",
                        &["SketchProjectGeometryCmd"],
                        &["Proietta geometria", "Project Geometry"],
                    ),
                    ("Poligono", "polygon", &["SketchPolygonCmd"], &["Poligono", "Polygon"]),
                    ("Spline", "spline", &["SketchSplineCmd"], &["Spline"]),
                    ("Punto", "point", &["SketchPointCmd"], &["Punto", "Point"]),
                    FINISH,
                ],
            ),
            context(
                "sketch3d",
                "Schizzo 3D",
                &[
                    ("Linea", "line", &["Sketch3DLineCmd"], &["Linea", "Line"]),
                    ("Spline", "spline", &["Sketch3DSplineCmd"], &["Spline"]),
                    ("Raccordo", "fillet", &["Sketch3DBendCmd"], &["Piega", "Bend"]),
                    ("Quota", "dimension", &["Sketch3DGeneralDimensionCmd", "Sketch3DDimensionCmd"], &["Quota", "Dimension"]),
                    FINISH,
                ],
            ),
            context(
                "assembly",
                "Assieme",
                &[
                    ("Posiziona", "place", &["AssemblyPlaceComponentCmd"], &["Posiziona", "Place"]),
                    ("Crea componente", "create", &["AssemblyCreateComponentCmd"], &["Crea", "Create"]),
                    ("Vincolo", "constraint", &["AssemblyConstraintCmd"], &["Vincolo", "Vincola", "Constrain"]),
                    ("Giunto", "joint", &["AssemblyJointCmd"], &["Giunto", "Joint"]),
                    (
                        "Sposta",
                        "move",
                        &["AssemblyMoveComponentCmd"],
                        &["Sposta componente", "Spostamento libero", "Free Move", "Move Component"],
                    ),
                    (
                        "Ruota",
                        "rotate",
                        &["AssemblyRotateComponentCmd"],
                        &["Ruota componente", "Rotazione libera", "Free Rotate", "Rotate Component"],
                    ),
                    (
                        "Serie",
                        "pattern",
                        &["AssemblyPatternComponentCmd"],
                        &["Serie", "Serie componenti", "Pattern", "Pattern Component"],
                    ),
                    ("Sostituisci", "copy", &["AssemblyReplaceCmd", "AssemblyReplaceComponentCmd"], &["Sostituisci", "Replace"]),
                    (
                        "Distinta",
                        "table",
                        &["AssemblyBillOfMaterialsCmd", "AppBillOfMaterialsCmd"],
                        &["Distinta componenti", "Bill of Materials"],
                    ),
                    PARAMETERS,
                    HOME,
                    SAVE,
                ],
            ),
            context(
                "drawing",
                "Tavola",
                &[
                    ("Vista base", "view", &["DrawingBaseViewCmd"], &["Base", "Vista base", "Base View"]),
                    (
                        "Vista proiettata",
                        "projected",
                        &["DrawingProjectedViewCmd"],
                        &["Proiettata", "Vista proiettata", "Projected", "Projected View"],
                    ),
                    (
                        "Sezione",
                        "section",
                        &["DrawingSectionViewCmd"],
                        &["Sezione", "Vista in sezione", "Section", "Section View"],
                    ),
                    (
                        "Dettaglio",
                        "detail",
                        &["DrawingDetailViewCmd"],
                        &["Dettaglio", "Vista di dettaglio", "Detail", "Detail View"],
                    ),
                    (
                        "Quota",
                        "dimension",
                        &["DrawingGeneralDimensionCmd"],
                        &["Quota", "Quota generale", "Dimension", "General Dimension"],
                    ),
                    ("Testo", "text", &["DrawingTextCmd"], &["Testo", "Text"]),
                    ("Nota foro", "hole", &["DrawingHoleThreadNotesCmd", "DrawingHoleNoteCmd"], &["Foro e filettatura", "Hole and Thread"]),
                    ("Bollatura", "balloon", &["DrawingBalloonCmd"], &["Numero di riferimento", "Bollatura", "Balloon"]),
                    ("Elenco parti", "table", &["DrawingPartsListCmd"], &["Elenco parti", "Parts List"]),
                    ZOOM,
                    SAVE,
                    ("Stampa", "print", &["AppFilePrintCmd"], &["Stampa", "Print"]),
                ],
            ),
            context("presentation", "Presentazione", &[HOME, SAVE]),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(id: &str, name: &str) -> Command {
        Command { id: id.into(), name: name.into() }
    }

    fn reference(commands: &[&str], names: &[&str]) -> CommandRef {
        CommandRef {
            commands: commands.iter().map(|s| s.to_string()).collect(),
            names: names.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn resolves_exact_then_reordered_then_by_name() {
        let all = [
            command("PartFilletCmd", "Raccordo"),
            command("SketchFilletCmd", "Raccordo"),
            command("SketchCircleCenterPointCmd", "Cerchio"),
            command("PartxExtrudeCmd", "Estrusione"),
        ];
        assert_eq!(reference(&["partfilletcmd"], &[]).resolve(&all), Some("PartFilletCmd"));
        assert_eq!(
            reference(&["SketchCenterPointCircleCmd"], &[]).resolve(&all),
            Some("SketchCircleCenterPointCmd")
        );
        assert_eq!(reference(&["PartExtrudeCmd"], &[]).resolve(&all), Some("PartxExtrudeCmd"));
        assert_eq!(reference(&["SketchRoundCmd"], &["Raccordo"]).resolve(&all), Some("SketchFilletCmd"));
        assert_eq!(reference(&["DrawingFilletCmd"], &["Raccordo"]).resolve(&all), None);
    }

    #[test]
    fn recognizes_contexts() {
        let c = inventor_context;
        assert_eq!(c("PMxPartSketchEnvironment", Some(12290), ""), Some("sketch"));
        assert_eq!(c("DLxDrawingSketchEnvironment", Some(12292), ""), Some("sketch"));
        assert_eq!(c("PMxPartEnvironment Sketch3D", Some(12290), ""), Some("sketch3d"));
        assert_eq!(c("X", Some(12290), "{9C464203-9BAE-11D3-8BAD-0060B0CE6BB4}"), Some("sheetmetal"));
        assert_eq!(c("X", Some(12291), ""), Some("assembly"));
        assert_eq!(c("", None, ""), Some("none"));
    }

    #[test]
    fn default_profiles_are_consistent() {
        for view in views() {
            assert!(icon_path(view.icon).is_some(), "{}", view.icon);
        }
        for profile in [inventor_profile(), keyboard_profile("X", "x.exe")] {
            for context in &profile.contexts {
                for (i, button) in context.buttons.iter().enumerate() {
                    assert!(icon_path(&button.icon).is_some(), "icona {} mancante", button.icon);
                    let id = button_id(&profile, context, i);
                    assert_eq!(find_button(std::slice::from_ref(&profile), &id), Some(button));
                    if let ButtonAction::Keys { keys } = &button.action {
                        crate::keys::parse(keys).unwrap();
                    }
                }
            }
        }
    }
}
