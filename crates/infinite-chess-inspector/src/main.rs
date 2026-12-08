use eframe::egui::{
    self, Align2, Color32, FontId, Grid, Pos2, Rect, ScrollArea, Sense, Shape, Stroke, StrokeKind,
    Vec2,
};
use infinite_chess_core::{
    AnalysisWindow, BenchmarkFixture, CandidateContainmentAnalysis, ContainmentWeights, Coord,
    EscapeTopology, EvaluationMode, Position, SafeSquareKind, SearchConfig, SearchResult,
    StabilityGrade, StabilityReport, TacticalRisk, TacticalRiskLevel, attack_rays_in_window,
    build_analysis_trace, coord, coord_key, coords_in_window, format_coord, load_fixture_dir,
    opposite, rank_containment_moves, search, stability_report_for_fixture, trace_to_json,
    window_around,
};
use std::path::{Path, PathBuf};

fn main() -> eframe::Result {
    let fixtures_dir = parse_fixtures_dir();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("BoundaryChessEngine Lab")
            .with_inner_size([1420.0, 940.0]),
        ..Default::default()
    };
    eframe::run_native(
        "BoundaryChessEngine Lab",
        options,
        Box::new(|_cc| Ok(Box::new(InspectorApp::new(fixtures_dir)))),
    )
}

fn parse_fixtures_dir() -> PathBuf {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--fixtures-dir"
            && let Some(path) = args.next()
        {
            return PathBuf::from(path);
        }
    }
    PathBuf::from("src/fixtures")
}

struct InspectorApp {
    fixtures_dir: PathBuf,
    fixtures: Vec<BenchmarkFixture>,
    selected_fixture: usize,
    selected_candidate: usize,
    show_after: bool,
    show_safe: bool,
    show_attacked: bool,
    show_rays: bool,
    show_components: bool,
    show_boundary: bool,
    analysis_radius: i64,
    weights: ContainmentWeights,
    status: String,
    export_path: PathBuf,
    stability_report: Option<StabilityReport>,
    stability_fixture_index: Option<usize>,
}

impl InspectorApp {
    fn new(fixtures_dir: PathBuf) -> Self {
        let (fixtures, status) = match load_fixture_dir(&fixtures_dir) {
            Ok(fixtures) => {
                let status = format!(
                    "Loaded {} fixtures from {}",
                    fixtures.len(),
                    fixtures_dir.display()
                );
                (fixtures, status)
            }
            Err(error) => (Vec::new(), format!("Could not load fixtures: {error:#}")),
        };
        let analysis_radius = fixtures
            .first()
            .map(|fixture| fixture.analysis_window.radius())
            .unwrap_or(5);
        Self {
            fixtures_dir,
            fixtures,
            selected_fixture: 0,
            selected_candidate: 0,
            show_after: false,
            show_safe: true,
            show_attacked: true,
            show_rays: true,
            show_components: true,
            show_boundary: true,
            analysis_radius,
            weights: ContainmentWeights::default(),
            status,
            export_path: PathBuf::from("artifacts/traces/inspector-export.json"),
            stability_report: None,
            stability_fixture_index: None,
        }
    }

    fn current_fixture(&self) -> Option<&BenchmarkFixture> {
        self.fixtures.get(self.selected_fixture)
    }

    fn analysis_window(&self, fixture: &BenchmarkFixture) -> anyhow::Result<AnalysisWindow> {
        let defender = opposite(fixture.side_to_analyze);
        let king = fixture.position.find_king(defender)?;
        window_around(king.coord, self.analysis_radius)
    }

    fn ensure_stability_report(&mut self, fixture_index: usize) -> anyhow::Result<()> {
        if self.stability_fixture_index == Some(fixture_index) && self.stability_report.is_some() {
            return Ok(());
        }
        let fixture = self
            .fixtures
            .get(fixture_index)
            .expect("fixture index out of bounds");
        self.stability_report = Some(stability_report_for_fixture(fixture, &STABILITY_WINDOWS)?);
        self.stability_fixture_index = Some(fixture_index);
        Ok(())
    }

    fn analysis(&mut self) -> anyhow::Result<Option<InspectorAnalysis>> {
        if self.fixtures.is_empty() {
            return Ok(None);
        }
        let fixture_index = self.selected_fixture;
        self.ensure_stability_report(fixture_index)?;
        let Some(fixture) = self.current_fixture() else {
            return Ok(None);
        };
        let window = self.analysis_window(fixture)?;
        let result = rank_containment_moves(
            &fixture.position,
            fixture.side_to_analyze,
            window,
            &fixture.candidate_moves,
            self.weights,
        )?;
        let selected_index = self
            .selected_candidate
            .min(result.candidates.len().saturating_sub(1));
        let selected = result.candidates.get(selected_index).cloned();
        let display_position = if self.show_after {
            selected
                .as_ref()
                .map(|candidate| {
                    fixture
                        .position
                        .apply_candidate_move(&candidate.move_, fixture.side_to_analyze)
                        .position
                })
                .unwrap_or_else(|| fixture.position.clone())
        } else {
            fixture.position.clone()
        };
        let display_topology = if self.show_after {
            selected
                .as_ref()
                .map(|candidate| candidate.after.clone())
                .unwrap_or_else(|| result.before.clone())
        } else {
            result.before.clone()
        };
        let tactical_risk = selected
            .as_ref()
            .map(|candidate| candidate.tactical_risk.clone())
            .unwrap_or_else(TacticalRisk::none);
        let search_depth1 = Self::run_search(fixture, window, 1, 50);
        let search_depth2 = Self::run_search(fixture, window, 2, 50);
        Ok(Some(InspectorAnalysis {
            result,
            selected,
            display_position,
            display_topology,
            window,
            tactical_risk,
            stability_report: self.stability_report.clone(),
            search_depth1,
            search_depth2,
        }))
    }

    fn run_search(
        fixture: &BenchmarkFixture,
        window: AnalysisWindow,
        depth: u32,
        move_cap: usize,
    ) -> Option<SearchResult> {
        let config = SearchConfig {
            analysis_window: window,
            depth,
            move_cap_policy: infinite_chess_core::MoveCapPolicy::Fixed(move_cap),
            evaluation_mode: EvaluationMode::Combined,
            iterative_deepening: false,
            max_depth: depth,
            node_budget: None,
            enable_move_ordering: true,
            enable_tt: true,
            enable_quiescence: true,
            q_depth: 2,
            enable_eval_cache: false,
            fast_eval_ply_threshold: None,
            learned_evaluator: None,
            enable_symbolic_events: false,
        };
        search(&fixture.position, fixture.side_to_analyze, config).ok()
    }

    fn search_panel(&self, ui: &mut egui::Ui, analysis: &InspectorAnalysis) {
        ui.separator();
        ui.heading("Bounded Search");
        ui.label("Depth-1 and depth-2 best moves from the current window (move cap 50).");
        if let Some(result) = &analysis.search_depth1 {
            ui.label(format!(
                "D1 best: {} | score: {} | nodes: {} | cap hit: {}",
                result
                    .best_move
                    .as_ref()
                    .map(|m| m.label())
                    .unwrap_or_else(|| "(none)".to_string()),
                result.score,
                result.nodes_searched,
                result.move_cap_hit
            ));
        } else {
            ui.label("D1 search: unavailable");
        }
        if let Some(result) = &analysis.search_depth2 {
            ui.label(format!(
                "D2 best: {} | score: {} | nodes: {} | cap hit: {}",
                result
                    .best_move
                    .as_ref()
                    .map(|m| m.label())
                    .unwrap_or_else(|| "(none)".to_string()),
                result.score,
                result.nodes_searched,
                result.move_cap_hit
            ));
        } else {
            ui.label("D2 search: unavailable");
        }
        ui.label("Search is window-bounded and depth-limited; scores are not engine strength.");
    }

    fn selected_move_search_warnings(&self, ui: &mut egui::Ui, analysis: &InspectorAnalysis) {
        if let (Some(selected), Some(d2)) = (&analysis.selected, &analysis.search_depth2) {
            if d2.move_cap_hit {
                ui.colored_label(
                    Color32::from_rgb(255, 152, 0),
                    "Depth-2 search hit the move cap; evaluation of this move is bounded.",
                );
            }
            if let Some(best) = &d2.best_move
                && best.to == selected.move_.to
                && best.from == selected.move_.from
            {
                ui.colored_label(
                    Color32::from_rgb(76, 175, 80),
                    "Selected move matches depth-2 search best.",
                );
            }
            if !selected.tactical_risk.reasons.is_empty() {
                ui.label("Tactical/exchange warnings:");
                for reason in &selected.tactical_risk.reasons {
                    ui.label(format!("• {reason}"));
                }
            }
        }
    }

    fn export_trace(&mut self) {
        let Some(fixture) = self.current_fixture() else {
            self.status = "No fixture loaded.".to_string();
            return;
        };
        match self.analysis_window(fixture).and_then(|window| {
            let result = rank_containment_moves(
                &fixture.position,
                fixture.side_to_analyze,
                window,
                &fixture.candidate_moves,
                self.weights,
            )?;
            let trace = build_analysis_trace(fixture, &result)?;
            let json = trace_to_json(&trace)?;
            write_text(&self.export_path, &json)?;
            Ok(())
        }) {
            Ok(()) => {
                self.status = format!("Trace exported to {}", self.export_path.display());
            }
            Err(error) => {
                self.status = format!("Trace export failed: {error:#}");
            }
        }
    }

    fn reload(&mut self) {
        match load_fixture_dir(&self.fixtures_dir) {
            Ok(fixtures) => {
                self.fixtures = fixtures;
                self.selected_fixture = self
                    .selected_fixture
                    .min(self.fixtures.len().saturating_sub(1));
                self.selected_candidate = 0;
                self.stability_report = None;
                self.stability_fixture_index = None;
                self.status = format!(
                    "Reloaded {} fixtures from {}",
                    self.fixtures.len(),
                    self.fixtures_dir.display()
                );
            }
            Err(error) => {
                self.status = format!("Reload failed: {error:#}");
            }
        }
    }
}

const STABILITY_WINDOWS: [i64; 4] = [4, 6, 8, 10];

#[derive(Clone)]
struct InspectorAnalysis {
    result: infinite_chess_core::RankedContainmentResult,
    selected: Option<CandidateContainmentAnalysis>,
    display_position: Position,
    display_topology: EscapeTopology,
    window: AnalysisWindow,
    tactical_risk: TacticalRisk,
    stability_report: Option<StabilityReport>,
    search_depth1: Option<SearchResult>,
    search_depth2: Option<SearchResult>,
}

impl eframe::App for InspectorApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Panel::top("top_bar").show_inside(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("BoundaryChessEngine Lab");
                ui.separator();
                ui.label(&self.status);
            });
        });

        egui::Panel::left("control_panel")
            .resizable(true)
            .default_size(300.0)
            .show_inside(ui, |ui| self.control_panel(ui));

        egui::Panel::right("metric_panel")
            .resizable(true)
            .default_size(420.0)
            .show_inside(ui, |ui| self.metric_panel(ui));

        egui::CentralPanel::default().show_inside(ui, |ui| match self.analysis() {
            Ok(Some(analysis)) => board_panel(ui, self, &analysis),
            Ok(None) => {
                ui.centered_and_justified(|ui| {
                    ui.label("No fixtures loaded.");
                });
            }
            Err(error) => {
                ui.centered_and_justified(|ui| {
                    ui.label(format!("Analysis failed: {error:#}"));
                });
            }
        });
    }
}

impl InspectorApp {
    fn control_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("Fixtures");
        let selected_name = self
            .current_fixture()
            .map(|fixture| fixture.name.as_str())
            .unwrap_or("(none)");
        egui::ComboBox::from_id_salt("fixture_select")
            .selected_text(selected_name)
            .show_ui(ui, |ui| {
                for (index, fixture) in self.fixtures.iter().enumerate() {
                    if ui
                        .selectable_value(&mut self.selected_fixture, index, &fixture.name)
                        .clicked()
                    {
                        self.selected_candidate = 0;
                        self.analysis_radius = fixture.analysis_window.radius();
                        self.stability_report = None;
                        self.stability_fixture_index = None;
                    }
                }
            });
        ui.horizontal(|ui| {
            if ui.button("Reload").clicked() {
                self.reload();
            }
            ui.checkbox(&mut self.show_after, "After move");
        });

        ui.add(egui::Slider::new(&mut self.analysis_radius, 2..=10).text("Window radius"));

        ui.separator();
        ui.heading("Overlays");
        ui.checkbox(&mut self.show_safe, "Safe squares");
        ui.checkbox(&mut self.show_attacked, "Unsafe squares");
        ui.checkbox(&mut self.show_components, "Components");
        ui.checkbox(&mut self.show_boundary, "Boundary leaks");
        ui.checkbox(&mut self.show_rays, "Attack rays");

        ui.separator();
        ui.heading("Weights");
        ui.add(egui::Slider::new(&mut self.weights.safe_squares, -5..=8).text("Safe count"));
        ui.add(
            egui::Slider::new(&mut self.weights.king_reachable_safe, -5..=10).text("King region"),
        );
        ui.add(
            egui::Slider::new(&mut self.weights.king_escape_ports, -5..=15).text("Escape ports"),
        );
        ui.add(
            egui::Slider::new(&mut self.weights.reachable_boundary, -5..=12).text("Boundary leaks"),
        );
        ui.add(egui::Slider::new(&mut self.weights.split_bonus, 0..=20).text("Split bonus"));
        ui.add(egui::Slider::new(&mut self.weights.stabilization_bonus, 0..=12).text("Stabilize"));
        ui.add(egui::Slider::new(&mut self.weights.check_bonus, 0..=12).text("Check"));

        ui.separator();
        ui.heading("Export");
        let mut export_path = self.export_path.display().to_string();
        if ui.text_edit_singleline(&mut export_path).lost_focus() {
            self.export_path = PathBuf::from(export_path);
        }
        if ui.button("Export Trace JSON").clicked() {
            self.export_trace();
        }

        ui.separator();
        ui.heading("Help / Legend");
        ui.label(
            "Safe squares (green): king destinations that are not attacked in the finite window.",
        );
        ui.label("Unsafe squares (red tint): occupied or attacked inside the window.");
        ui.label("Component colors: each connected safe region gets its own color; the king can only reach squares in the same component as him.");
        ui.label("Boundary leaks (yellow square outline): safe squares touching the edge of the sampled window; the view may miss further escape routes beyond it.");
        ui.label("Attack rays (blue lines): sliding-piece attack paths that create the cage.");
        ui.label("Tactical risk: simple attacker/defender flags, not a proof. A move can look topologically strong and still lose material.");
        ui.label("Stability grade: ranks the same fixture across larger windows. Stable means the same top move and small score variance; Unstable means the recommendation changes with window size.");
        ui.label("Topology is heuristic. Boundary leaks mean the view is not proof of mate or real infinite-board containment.");
    }

    fn metric_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("Analysis Inspector");
        ui.label("↓ Scroll for more analysis");
        ui.separator();

        let Ok(Some(analysis)) = self.analysis() else {
            ui.label("Metrics unavailable.");
            return;
        };

        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.heading("Candidate Ranking");
                for (index, candidate) in analysis.result.candidates.iter().enumerate() {
                    let label = format!(
                        "{}  score {}",
                        candidate.move_.label(),
                        candidate
                            .containment_score
                            .map(|score| score.to_string())
                            .unwrap_or_else(|| "-Infinity".to_string())
                    );
                    ui.selectable_value(&mut self.selected_candidate, index, label);
                }

                ui.separator();
                ui.heading("Topology Metrics");
                metric_row(
                    ui,
                    "Safe before",
                    analysis.result.before.safety.safe_square_count,
                );
                metric_row(
                    ui,
                    "Safe shown",
                    analysis.display_topology.safety.safe_square_count,
                );
                metric_row(
                    ui,
                    "King region before",
                    analysis.result.before.king_reachable_safe_count,
                );
                metric_row(
                    ui,
                    "King region shown",
                    analysis.display_topology.king_reachable_safe_count,
                );
                metric_row(
                    ui,
                    "Ports before",
                    analysis.result.before.king_escape_port_count,
                );
                metric_row(
                    ui,
                    "Ports shown",
                    analysis.display_topology.king_escape_port_count,
                );
                metric_row(
                    ui,
                    "Boundary before",
                    analysis.result.before.king_reachable_boundary_count,
                );
                metric_row(
                    ui,
                    "Boundary shown",
                    analysis.display_topology.king_reachable_boundary_count,
                );
                metric_row(
                    ui,
                    "Components shown",
                    analysis.display_topology.components.len(),
                );

                if let Some(candidate) = &analysis.selected {
                    ui.separator();
                    ui.heading("Selected Move");
                    ui.label(format!(
                        "{}>{}",
                        format_coord(candidate.move_.from),
                        format_coord(candidate.move_.to)
                    ));
                    ui.label(format!("Semilegal: {}", candidate.semilegal));
                    ui.label(format!(
                        "Deltas: safe {}, king-region {}, ports {}, boundary {}, components {}",
                        candidate.deltas.safe_squares,
                        candidate.deltas.king_reachable_safe,
                        candidate.deltas.king_escape_ports,
                        candidate.deltas.reachable_boundary,
                        candidate.deltas.reachable_components
                    ));
                    ui.label(format!(
                        "Baselines: material {}, mobility {}, safe-count {}",
                        candidate.baseline.deltas.material_delta,
                        candidate.baseline.deltas.local_king_mobility_delta,
                        candidate.baseline.deltas.naive_safe_square_delta
                    ));
                    ui.label(format!(
                        "Combined baseline: {}",
                        candidate.baseline.after.score
                    ));
                    ui.separator();
                    ui.heading("Explanation");
                    for line in &candidate.explanation {
                        ui.label(line);
                    }
                }

                ui.separator();
                ui.heading("Tactical Risk");
                self.tactical_risk_panel(ui, &analysis.tactical_risk);

                if let Some(report) = &analysis.stability_report {
                    ui.separator();
                    ui.heading("Stability");
                    self.stability_panel(ui, report);
                }

                self.search_panel(ui, &analysis);
                self.selected_move_search_warnings(ui, &analysis);
            });
    }

    fn tactical_risk_panel(&self, ui: &mut egui::Ui, risk: &TacticalRisk) {
        let (level_text, level_color) = match risk.level {
            TacticalRiskLevel::None => ("None", Color32::from_rgb(76, 175, 80)),
            TacticalRiskLevel::Low => ("Low", Color32::from_rgb(255, 235, 59)),
            TacticalRiskLevel::Medium => ("Medium", Color32::from_rgb(255, 152, 0)),
            TacticalRiskLevel::High => ("High", Color32::from_rgb(244, 67, 54)),
        };
        ui.horizontal(|ui| {
            ui.label("Risk level:");
            ui.colored_label(level_color, level_text);
        });
        ui.label(format!(
            "Attacked by: {}   Defended by: {}",
            risk.attacker_count, risk.defender_count
        ));
        ui.label(format!(
            "Moved piece attacked: {}",
            flag_text(risk.moved_piece_attacked)
        ));
        ui.label(format!(
            "Hanging major piece: {}",
            flag_text(risk.hanging_major_piece)
        ));
        ui.label(format!(
            "Royal collision: {}",
            flag_text(risk.royal_collision)
        ));
        if risk.reasons.is_empty() {
            ui.label("No risk flags.");
        } else {
            ui.label("Reasons:");
            for reason in &risk.reasons {
                ui.label(format!("• {reason}"));
            }
        }
    }

    fn stability_panel(&self, ui: &mut egui::Ui, report: &StabilityReport) {
        let grade_text = match report.grade {
            StabilityGrade::Stable => "Stable",
            StabilityGrade::Moderate => "Moderate",
            StabilityGrade::Unstable => "Unstable",
        };
        let grade_color = match report.grade {
            StabilityGrade::Stable => Color32::from_rgb(76, 175, 80),
            StabilityGrade::Moderate => Color32::from_rgb(255, 152, 0),
            StabilityGrade::Unstable => Color32::from_rgb(244, 67, 54),
        };
        ui.horizontal(|ui| {
            ui.label("Grade:");
            ui.colored_label(grade_color, grade_text);
        });
        ui.label(format!(
            "Top move consistent: {}",
            if report.top_move_consistent {
                "Yes"
            } else {
                "No"
            }
        ));
        ui.label(format!("Score variance: {}", report.score_variance));
        ui.label(format!(
            "Boundary leaks persistent: {}",
            if report.boundary_leak_persistent {
                "Yes"
            } else {
                "No"
            }
        ));

        if !report.top_move_consistent {
            ui.colored_label(
                Color32::from_rgb(255, 152, 0),
                "Top move changes across window sizes.",
            );
        }

        ui.separator();
        ui.label("Per-window results:");
        Grid::new("stability_grid").show(ui, |ui| {
            ui.strong("Radius");
            ui.strong("Top move");
            ui.strong("Score");
            ui.strong("King region");
            ui.strong("Leaks");
            ui.end_row();

            let first_top = report
                .windows
                .first()
                .map(|window| window.top_move.as_str());
            for window in &report.windows {
                let consistent = first_top == Some(window.top_move.as_str());
                let top_color = if consistent {
                    ui.visuals().text_color()
                } else {
                    Color32::from_rgb(244, 67, 54)
                };
                ui.monospace(window.radius.to_string());
                ui.colored_label(top_color, &window.top_move);
                ui.monospace(
                    window
                        .containment_score
                        .map(|score| score.to_string())
                        .unwrap_or_else(|| "-∞".to_string()),
                );
                ui.monospace(window.king_reachable_safe.to_string());
                ui.monospace(window.king_reachable_boundary_count.to_string());
                ui.end_row();
            }
        });
    }
}

fn flag_text(value: bool) -> &'static str {
    if value { "✓ yes" } else { "— no" }
}

fn metric_row(ui: &mut egui::Ui, label: &str, value: usize) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.monospace(value.to_string());
        });
    });
}

fn board_panel(ui: &mut egui::Ui, app: &InspectorApp, analysis: &InspectorAnalysis) {
    ui.horizontal(|ui| {
        ui.label(if app.show_after { "After" } else { "Before" });
        ui.label(format!(
            "Window x={}..{}, y={}..{}",
            analysis.window.min_x,
            analysis.window.max_x,
            analysis.window.min_y,
            analysis.window.max_y
        ));
    });
    let desired = ui.available_size();
    let side = desired.x.min(desired.y).max(320.0);
    let (rect, _response) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
    let painter = ui.painter_at(rect);
    draw_board(&painter, rect, app, analysis);
}

fn draw_board(
    painter: &egui::Painter,
    rect: Rect,
    app: &InspectorApp,
    analysis: &InspectorAnalysis,
) {
    let window = analysis.window;
    let width = (window.max_x - window.min_x + 1) as f32;
    let height = (window.max_y - window.min_y + 1) as f32;
    let cell = (rect.width() / width).min(rect.height() / height);
    let board_size = Vec2::new(cell * width, cell * height);
    let board_rect = Rect::from_min_size(
        Pos2::new(
            rect.center().x - board_size.x / 2.0,
            rect.center().y - board_size.y / 2.0,
        ),
        board_size,
    );

    painter.rect_filled(board_rect, 0.0, Color32::from_rgb(24, 25, 26));
    for square in coords_in_window(window) {
        let square_rect = square_rect(board_rect, window, square, cell);
        let parity = (square.x + square.y).rem_euclid(2);
        let base = if parity == 0 {
            Color32::from_rgb(48, 51, 52)
        } else {
            Color32::from_rgb(38, 40, 42)
        };
        painter.rect_filled(square_rect, 0.0, base);
    }

    if app.show_attacked {
        for square in coords_in_window(window) {
            let key = coord_key(square);
            if !analysis
                .display_topology
                .safety
                .safe_squares
                .contains_key(&key)
            {
                painter.rect_filled(
                    square_rect(board_rect, window, square, cell).shrink(1.0),
                    0.0,
                    Color32::from_rgba_unmultiplied(140, 31, 38, 78),
                );
            }
        }
    }

    if app.show_safe || app.show_components || app.show_boundary {
        for safe in analysis.display_topology.safety.safe_squares.values() {
            let mut color = if app.show_components {
                let component = analysis
                    .display_topology
                    .component_by_square
                    .get(&safe.key)
                    .copied()
                    .unwrap_or(0);
                component_color(component)
            } else {
                Color32::from_rgba_unmultiplied(49, 168, 96, 104)
            };
            if safe.kind == SafeSquareKind::CurrentKing {
                color = Color32::from_rgba_unmultiplied(255, 213, 74, 130);
            }
            if app.show_safe || app.show_components {
                painter.rect_filled(
                    square_rect(board_rect, window, safe.coord, cell).shrink(2.0),
                    1.5,
                    color,
                );
            }
            if app.show_boundary && safe.boundary {
                painter.rect_stroke(
                    square_rect(board_rect, window, safe.coord, cell).shrink(2.0),
                    0.0,
                    Stroke::new(2.0_f32, Color32::from_rgb(255, 232, 132)),
                    StrokeKind::Inside,
                );
            }
        }
    }

    if app.show_rays {
        let rays = attack_rays_in_window(
            &analysis.display_position,
            analysis.result.side_to_analyze,
            window,
        );
        for ray in rays {
            for pair in ray.squares.windows(2) {
                painter.line_segment(
                    [
                        square_center(board_rect, window, pair[0], cell),
                        square_center(board_rect, window, pair[1], cell),
                    ],
                    Stroke::new(1.2_f32, Color32::from_rgba_unmultiplied(99, 170, 255, 105)),
                );
            }
        }
    }

    if let Some(candidate) = &analysis.selected {
        let from = square_center(board_rect, window, candidate.move_.from, cell);
        let to = square_center(board_rect, window, candidate.move_.to, cell);
        painter.line_segment(
            [from, to],
            Stroke::new(3.0_f32, Color32::from_rgb(250, 182, 78)),
        );
        painter.add(Shape::circle_filled(
            to,
            cell * 0.16,
            Color32::from_rgb(250, 182, 78),
        ));
    }

    for piece in analysis.display_position.all_pieces() {
        let center = square_center(board_rect, window, piece.coord, cell);
        let fill = if piece.color == analysis.result.side_to_analyze {
            Color32::from_rgb(235, 238, 233)
        } else {
            Color32::from_rgb(20, 20, 20)
        };
        let stroke = if piece.piece_type == infinite_chess_core::PieceType::King {
            Stroke::new(2.0_f32, Color32::from_rgb(255, 213, 74))
        } else {
            Stroke::new(1.0_f32, Color32::from_rgb(108, 112, 116))
        };
        painter.circle_filled(center, cell * 0.32, fill);
        painter.circle_stroke(center, cell * 0.32, stroke);
        painter.text(
            center,
            Align2::CENTER_CENTER,
            piece_letter(piece.piece_type),
            FontId::monospace((cell * 0.38).clamp(12.0, 24.0)),
            if piece.color == analysis.result.side_to_analyze {
                Color32::from_rgb(30, 31, 32)
            } else {
                Color32::from_rgb(235, 238, 233)
            },
        );
    }

    for x in window.min_x..=window.max_x {
        let bottom = coord(x, window.min_y);
        painter.text(
            square_center(board_rect, window, bottom, cell) + Vec2::new(0.0, cell * 0.38),
            Align2::CENTER_CENTER,
            x.to_string(),
            FontId::monospace((cell * 0.18).clamp(7.0, 11.0)),
            Color32::from_rgb(155, 160, 162),
        );
    }
    for y in window.min_y..=window.max_y {
        let left = coord(window.min_x, y);
        painter.text(
            square_center(board_rect, window, left, cell) + Vec2::new(-cell * 0.38, 0.0),
            Align2::CENTER_CENTER,
            y.to_string(),
            FontId::monospace((cell * 0.18).clamp(7.0, 11.0)),
            Color32::from_rgb(155, 160, 162),
        );
    }

    painter.rect_stroke(
        board_rect,
        0.0,
        Stroke::new(1.5_f32, Color32::from_rgb(115, 119, 122)),
        StrokeKind::Inside,
    );
}

fn square_rect(board_rect: Rect, window: AnalysisWindow, square: Coord, cell: f32) -> Rect {
    let x = (square.x - window.min_x) as f32;
    let y = (window.max_y - square.y) as f32;
    Rect::from_min_size(
        Pos2::new(board_rect.left() + x * cell, board_rect.top() + y * cell),
        Vec2::splat(cell),
    )
}

fn square_center(board_rect: Rect, window: AnalysisWindow, square: Coord, cell: f32) -> Pos2 {
    square_rect(board_rect, window, square, cell).center()
}

fn component_color(component: usize) -> Color32 {
    match component % 8 {
        0 => Color32::from_rgba_unmultiplied(64, 172, 111, 116),
        1 => Color32::from_rgba_unmultiplied(82, 146, 232, 112),
        2 => Color32::from_rgba_unmultiplied(225, 132, 72, 108),
        3 => Color32::from_rgba_unmultiplied(184, 112, 214, 108),
        4 => Color32::from_rgba_unmultiplied(84, 190, 198, 108),
        5 => Color32::from_rgba_unmultiplied(230, 199, 85, 108),
        6 => Color32::from_rgba_unmultiplied(214, 92, 118, 108),
        _ => Color32::from_rgba_unmultiplied(151, 178, 88, 108),
    }
}

fn piece_letter(piece_type: infinite_chess_core::PieceType) -> &'static str {
    match piece_type {
        infinite_chess_core::PieceType::King => "K",
        infinite_chess_core::PieceType::Queen => "Q",
        infinite_chess_core::PieceType::Rook => "R",
        infinite_chess_core::PieceType::Bishop => "B",
        infinite_chess_core::PieceType::Knight => "N",
        infinite_chess_core::PieceType::Pawn => "P",
    }
}

fn write_text(path: &Path, text: &str) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, text)?;
    Ok(())
}
