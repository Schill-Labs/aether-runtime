//! Native `aether-studio` Cinematics, Audio, Gameplay & ETAS Networking Workstation Panel:
//! Sequencer, Movie Render Queue (MRQ), MetaSounds DSP, Gameplay Ability System (GAS) +
//! StateTree, Mass 100k Crowd SoA ECS, and Sentience-Interactive ETAS v11 Tickless Networking.

use crate::ui::{PanelId, Rect, UiBuilder};
use aether_core::{
    AbilitySystemComponent, CinematicSequence, ClaimedTime, EtasClientAction, EtasCustodian,
    EtasCustodyLedger, EtasCustodyMove, EtasDecisionKey, EtasEntityHandoff, EtasEpoch,
    EtasInputPacket, EtasServerEngine, EtasShardId, EtasShardMachine, EvaluatedCinematicFrame,
    EventTime, MassCrowdStats, MassCrowdWorld, MetaSoundGraph, PosMm, StateTreeGraph, VelMmS,
    WireTime, ETAS_JUDGING_WINDOW_NS, ETAS_PROTOCOL_VERSION,
};
use aether_render::{
    MovieRenderQueue, MrqAovPass, MrqJobConfig, MrqJobReport, MrqOutputFormat,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CinemaAudioSubTab {
    #[default]
    Sequencer,
    Mrq,
    MetaSounds,
    Gas,
    MassCrowd,
    EtasNet,
    /// Cue / graph / mixer editor over the engine's single audio mixer.
    Sound,
}

impl CinemaAudioSubTab {
    pub const ALL: [Self; 7] = [
        Self::Sequencer,
        Self::Mrq,
        Self::MetaSounds,
        Self::Gas,
        Self::MassCrowd,
        Self::EtasNet,
        Self::Sound,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Sequencer => "Seq",
            Self::Mrq => "MRQ",
            Self::MetaSounds => "Audio",
            Self::Gas => "GAS",
            Self::MassCrowd => "Crowd",
            Self::EtasNet => "ETAS",
            Self::Sound => "Sound",
        }
    }
}

pub struct CinemaAudioPanel {
    pub sub_tab: CinemaAudioSubTab,
    pub sequence: CinematicSequence,
    pub seq_time_s: f32,
    pub last_frame: Option<EvaluatedCinematicFrame>,
    pub mrq: MovieRenderQueue,
    pub last_mrq: Option<MrqJobReport>,
    pub metasound: MetaSoundGraph,
    pub last_audio_rms_db: f32,
    pub gas: AbilitySystemComponent,
    pub state_tree: StateTreeGraph,
    pub gas_time_s: f32,
    pub crowd: MassCrowdWorld,
    pub last_crowd_stats: Option<MassCrowdStats>,
    pub etas_server: EtasServerEngine,
    pub etas_shards: EtasShardMachine,
    pub etas_custody: EtasCustodyLedger,
    pub etas_seq: u32,
    pub sound: crate::sound_editor::SoundEditor,
    pub status: String,
}

impl Default for CinemaAudioPanel {
    fn default() -> Self {
        let mut etas_server = EtasServerEngine::default();
        etas_server.spawn_entity(1, EventTime::new(0), PosMm::new(0, 0, 0), VelMmS::new(0, 0, 0));
        etas_server.spawn_entity(
            2,
            EventTime::new(0),
            PosMm::new(10_000, 0, 0),
            VelMmS::new(0, 0, 0),
        );

        let mut etas_shards = EtasShardMachine::new(EtasShardId(1));
        etas_shards.add_entity(1, PosMm::new(0, 0, 0), VelMmS::new(1_000, 0, 0));

        let mut etas_custody = EtasCustodyLedger::new();
        etas_custody.register_item(1001, EtasCustodian::WorldService);

        Self {
            sub_tab: CinemaAudioSubTab::Sequencer,
            sequence: CinematicSequence::preset_hero_reveal(),
            seq_time_s: 0.0,
            last_frame: None,
            mrq: MovieRenderQueue::new(),
            last_mrq: None,
            metasound: MetaSoundGraph::preset_sci_fi_laser(),
            last_audio_rms_db: -120.0,
            gas: AbilitySystemComponent::preset_action_rpg_hero(),
            state_tree: StateTreeGraph::preset_tactical_soldier_tree(),
            gas_time_s: 0.0,
            crowd: MassCrowdWorld::new_crowd(10_000, 150.0, 42),
            last_crowd_stats: None,
            etas_server,
            etas_shards,
            etas_custody,
            etas_seq: 0,
            sound: crate::sound_editor::SoundEditor::new(),
            status: "Cinema & Audio ready (Seq / MRQ / MetaSounds / GAS / Crowd / ETAS v11)"
                .to_string(),
        }
    }
}

impl CinemaAudioPanel {
    pub fn eval_sequencer_step(&mut self, delta_s: f32) -> EvaluatedCinematicFrame {
        let next_t = self.seq_time_s + delta_s;
        self.seq_time_s = if self.sequence.duration_s > 0.0 && next_t > self.sequence.duration_s {
            next_t % self.sequence.duration_s
        } else {
            next_t.max(0.0)
        };
        let frame = self.sequence.evaluate(self.seq_time_s);
        self.status = format!(
            "Seq '{}' @ {:.2}s | cam={} | fov={:.1}deg | focus={:.1}m | audio={} vfx={} facs={}",
            self.sequence.name,
            frame.time_s,
            frame.active_camera_index,
            frame.fovy_deg,
            frame.focus_distance_m,
            frame.triggered_audio.len(),
            frame.triggered_vfx.len(),
            frame.active_facs.len()
        );
        self.last_frame = Some(frame.clone());
        frame
    }

    pub fn queue_mrq_4f(&mut self) {
        let job_idx = self.mrq.pending_count() + self.mrq.completed_reports().len() + 1;
        self.mrq.enqueue(MrqJobConfig {
            job_name: format!("seq_shot_{job_idx:02}"),
            width: 64,
            height: 36,
            fps: 24.0,
            start_frame: 0,
            end_frame: 3,
            temporal_samples: 2,
            spatial_samples: 2,
            format: MrqOutputFormat::PpmRgb,
            aov_passes: vec![MrqAovPass::Beauty, MrqAovPass::Depth],
            output_dir: None,
        });
        self.status = format!(
            "MRQ queued 4F in-memory job (pending={})",
            self.mrq.pending_count()
        );
    }

    pub fn run_mrq_next(&mut self) -> Result<MrqJobReport, String> {
        match self.mrq.execute_next_job() {
            Ok(report) => {
                self.status = format!(
                    "MRQ '{}' done: {}F | {} AOVs | {} B | luma={:.3} | {:.2}ms",
                    report.job_name,
                    report.frames_rendered,
                    report.aov_passes_exported,
                    report.total_bytes,
                    report.avg_luma,
                    report.elapsed_ms
                );
                self.last_mrq = Some(report.clone());
                Ok(report)
            }
            Err(err) => {
                self.status = format!("MRQ: {err}");
                Err(err)
            }
        }
    }

    pub fn render_metasound_dsp(&mut self) -> Result<f32, String> {
        match self.metasound.render_stereo(22_050, 0.25) {
            Ok(buf) => {
                self.last_audio_rms_db = buf.rms_db;
                self.status = format!(
                    "MetaSounds '{}': {} samples @ {}Hz | peak={:.1}dB | rms={:.1}dB",
                    self.metasound.name,
                    buf.left.len(),
                    buf.sample_rate,
                    buf.peak_db,
                    buf.rms_db
                );
                Ok(buf.rms_db)
            }
            Err(err) => {
                self.status = format!("MetaSounds error: {err}");
                Err(err)
            }
        }
    }

    pub fn activate_gas_ability(&mut self, ability_id: &str) -> bool {
        self.gas_time_s += 0.5;
        self.gas.tick(0.5, self.gas_time_s);
        match self.gas.try_activate_ability(ability_id, self.gas_time_s) {
            Ok(rep) => {
                self.status = format!(
                    "GAS '{}' OK @ {:.1}s | mana={:.0} stam={:.0} | tags={}",
                    rep.ability_id,
                    self.gas_time_s,
                    rep.remaining_mana,
                    rep.remaining_stamina,
                    rep.active_tags.len()
                );
                true
            }
            Err(err) => {
                self.status = format!("GAS: {err}");
                false
            }
        }
    }

    pub fn eval_state_tree(&mut self) {
        let tags = self.gas.active_tags();
        let rep = self.state_tree.evaluate(&tags);
        let task_name = rep.active_task.as_deref().unwrap_or("None");
        self.status = format!(
            "StateTree '{}': task={} | visited={} | status={:?}",
            rep.tree_name, task_name, rep.visited_nodes, rep.status
        );
    }

    pub fn step_crowd(&mut self) -> MassCrowdStats {
        let stats = self.crowd.step(1.0 / 60.0, [0.0, 0.0]);
        self.status = format!(
            "MassCrowd {} agents: H={} M={} L={} | {:.2}ms | avg_spd={:.1}m/s",
            stats.agent_count,
            stats.active_high_lod,
            stats.active_med_lod,
            stats.active_low_lod,
            stats.step_ms,
            stats.avg_speed
        );
        self.last_crowd_stats = Some(stats);
        stats
    }

    pub fn scale_crowd_100k(&mut self) -> MassCrowdStats {
        self.crowd = MassCrowdWorld::new_crowd(100_000, 250.0, 42);
        self.step_crowd()
    }

    pub fn etas_digest_prefix(&self) -> String {
        let hex = self.etas_server.decision_log.replay_digest_hex();
        hex.chars().take(12).collect()
    }

    pub fn etas_judge_4ms(&mut self) {
        self.etas_seq = self.etas_seq.saturating_add(1);
        let step_ns = i64::from(self.etas_seq).saturating_mul(ETAS_JUDGING_WINDOW_NS);
        let arrival = WireTime::new(step_ns);
        let claimed = ClaimedTime::new(step_ns.saturating_sub(ETAS_JUDGING_WINDOW_NS / 2));
        let pkt = EtasInputPacket {
            client_id: 1,
            entity_id: 1,
            seq: self.etas_seq,
            claimed_time: claimed,
            action: EtasClientAction::Move {
                vel: VelMmS::new(1_500, 0, 500),
            },
        };
        let judged = self.etas_server.ingest_packet(arrival, pkt);
        let resolved = self.etas_server.resolve_up_to(judged);
        let digest = self.etas_digest_prefix();
        self.status = format!(
            "ETAS v{ETAS_PROTOCOL_VERSION} judge 4ms: seq={} resolved={} log={} digest={digest}",
            self.etas_seq,
            resolved.len(),
            self.etas_server.decision_log.len()
        );
    }

    pub fn etas_shard_handoff(&mut self) {
        let next_epoch = EtasEpoch(self.etas_shards.epoch.0.saturating_add(1));
        let departing = self.etas_shards.owned_entities.contains(&1);
        let handoff = if departing {
            EtasEntityHandoff {
                entity_id: 1,
                from_shard: EtasShardId(1),
                to_shard: EtasShardId(2),
                epoch: next_epoch,
                pos: PosMm::new(4_000, 0, 0),
                vel: VelMmS::new(1_500, 0, 0),
            }
        } else {
            EtasEntityHandoff {
                entity_id: 1,
                from_shard: EtasShardId(2),
                to_shard: EtasShardId(1),
                epoch: next_epoch,
                pos: PosMm::new(4_000, 0, 0),
                vel: VelMmS::new(1_500, 0, 0),
            }
        };
        let digest = self.etas_digest_prefix();
        match self.etas_shards.commit_handoff(handoff) {
            Ok(()) => {
                self.status = format!(
                    "ETAS v{ETAS_PROTOCOL_VERSION} handoff {}->{} epoch={} owned={} digest={digest}",
                    handoff.from_shard.0,
                    handoff.to_shard.0,
                    self.etas_shards.epoch.0,
                    self.etas_shards.owned_entities.len()
                );
            }
            Err(err) => {
                self.status = format!("ETAS v{ETAS_PROTOCOL_VERSION} handoff err: {err}");
            }
        }
    }

    pub fn etas_custody_move(&mut self) {
        self.etas_seq = self.etas_seq.saturating_add(1);
        let current = self
            .etas_custody
            .owner_of(1001)
            .unwrap_or(EtasCustodian::WorldService);
        let next = match current {
            EtasCustodian::WorldService => EtasCustodian::Shard(EtasShardId(1)),
            EtasCustodian::Shard(_) => EtasCustodian::Player(1),
            EtasCustodian::Player(_) => EtasCustodian::WorldService,
        };
        let mv = EtasCustodyMove {
            key: EtasDecisionKey {
                judged_time: EventTime::new(
                    i64::from(self.etas_seq).saturating_mul(ETAS_JUDGING_WINDOW_NS),
                ),
                client_id: 1,
                seq: self.etas_seq,
            },
            item_id: 1001,
            from: current,
            to: next,
        };
        let outcome = self.etas_custody.apply_move(mv);
        let digest = self.etas_digest_prefix();
        self.status = format!(
            "ETAS v{ETAS_PROTOCOL_VERSION} custody #1001 -> {next:?} ({outcome:?}) digest={digest}"
        );
    }

    /// Render the Cinematics, Audio, Gameplay & ETAS Networking workstation panel inside `bounds`.
    /// Returns `true` if any action was triggered.
    pub fn render_panel(&mut self, ui: &mut UiBuilder, bounds: Rect) -> bool {
        if bounds.w < 120.0 || bounds.h < 90.0 {
            return false;
        }
        let mut changed = false;

        ui.draw.push_rect(
            [bounds.x, bounds.y, bounds.w, bounds.h],
            [0.085, 0.092, 0.112, 0.95],
            ui.palette.border,
            1.0,
            6.0,
        );

        let pad = 8.0;
        let max_x = bounds.right() - pad;
        let mut tx = bounds.x + pad;
        let ty = bounds.y + 6.0;
        let tab_w = 64.0f32.min((bounds.w - 2.0 * pad) / 7.0 - 3.0).max(34.0);
        for tab in CinemaAudioSubTab::ALL {
            if tx + tab_w > max_x {
                break;
            }
            let id = format!("cinaud.tab.{}", tab.label());
            if ui.button(
                PanelId::Viewport,
                &id,
                Rect::new(tx, ty, tab_w, 22.0),
                tab.label(),
                self.sub_tab == tab,
            ) {
                self.sub_tab = tab;
                changed = true;
            }
            tx += tab_w + 4.0;
        }

        if self.sub_tab == CinemaAudioSubTab::Sound {
            let inner = Rect::new(bounds.x, bounds.y + 32.0, bounds.w, (bounds.h - 32.0).max(0.0));
            return changed | self.sound.render_panel(ui, inner);
        }

        let content_y = ty + 30.0;
        let avail_w = (bounds.w - 2.0 * pad).max(40.0);
        let x0 = bounds.x + pad;
        let row2 = content_y + 28.0;
        let show_row2 = row2 + 24.0 < bounds.bottom() - 22.0;

        match self.sub_tab {
            CinemaAudioSubTab::Sequencer => {
                let mut bx = x0;
                type SeqPreset = (&'static str, &'static str, fn() -> CinematicSequence);
                let presets: [SeqPreset; 3] = [
                    ("Hero", "hero_reveal", CinematicSequence::preset_hero_reveal),
                    ("Chase", "car_chase", CinematicSequence::preset_car_chase),
                    (
                        "Dialogue",
                        "dialogue_closeups",
                        CinematicSequence::preset_dialogue_closeups,
                    ),
                ];
                for (label, name_key, ctor) in presets {
                    let bw = 66.0;
                    if bx + bw > max_x {
                        break;
                    }
                    let id = format!("cinaud.seq.preset.{label}");
                    if ui.button(
                        PanelId::Viewport,
                        &id,
                        Rect::new(bx, content_y, bw, 22.0),
                        label,
                        self.sequence.name == name_key,
                    ) {
                        self.sequence = ctor();
                        self.seq_time_s = 0.0;
                        self.last_frame = Some(self.sequence.evaluate(0.0));
                        self.status = format!(
                            "Sequencer loaded '{}' ({:.1}s, {} cams)",
                            self.sequence.name,
                            self.sequence.duration_s,
                            self.sequence.camera_tracks.len()
                        );
                        changed = true;
                    }
                    bx += bw + 4.0;
                }

                let bw_eval = 82.0;
                if bx + bw_eval <= max_x
                    && ui.button(
                        PanelId::Viewport,
                        "cinaud.seq.eval",
                        Rect::new(bx, content_y, bw_eval, 22.0),
                        "Eval +0.5s",
                        true,
                    )
                {
                    self.eval_sequencer_step(0.5);
                    changed = true;
                }

                if show_row2 && avail_w > 120.0 {
                    let readout = if let Some(ref f) = self.last_frame {
                        format!(
                            "Seq '{}' t={:.2}/{:.1}s | cam#{} | fov={:.1}deg | f/{:.1} | focus={:.2}m",
                            self.sequence.name,
                            f.time_s,
                            self.sequence.duration_s,
                            f.active_camera_index,
                            f.fovy_deg,
                            f.f_stop,
                            f.focus_distance_m
                        )
                    } else {
                        format!(
                            "Seq '{}' dur={:.1}s | tracks={} cuts={}",
                            self.sequence.name,
                            self.sequence.duration_s,
                            self.sequence.camera_tracks.len(),
                            self.sequence.camera_cuts.len()
                        )
                    };
                    ui.label(x0, row2 + 4.0, ui.palette.text_muted, &readout);
                }
            }
            CinemaAudioSubTab::Mrq => {
                let mut bx = x0;
                let bw_queue = 82.0;
                if bx + bw_queue <= max_x
                    && ui.button(
                        PanelId::Viewport,
                        "cinaud.mrq.queue4f",
                        Rect::new(bx, content_y, bw_queue, 22.0),
                        "Queue 4F",
                        false,
                    )
                {
                    self.queue_mrq_4f();
                    changed = true;
                }
                bx += bw_queue + 4.0;

                let bw_run = 82.0;
                if bx + bw_run <= max_x
                    && ui.button(
                        PanelId::Viewport,
                        "cinaud.mrq.run",
                        Rect::new(bx, content_y, bw_run, 22.0),
                        "Run MRQ",
                        true,
                    )
                {
                    let _ = self.run_mrq_next();
                    changed = true;
                }

                if show_row2 && avail_w > 120.0 {
                    let readout = if let Some(ref rep) = self.last_mrq {
                        format!(
                            "MRQ pending={} done={} | last='{}' {}F {}B luma={:.3}",
                            self.mrq.pending_count(),
                            self.mrq.completed_reports().len(),
                            rep.job_name,
                            rep.frames_rendered,
                            rep.total_bytes,
                            rep.avg_luma
                        )
                    } else {
                        format!(
                            "MRQ pending={} completed={} (in-memory AOV pipeline)",
                            self.mrq.pending_count(),
                            self.mrq.completed_reports().len()
                        )
                    };
                    ui.label(x0, row2 + 4.0, ui.palette.text_muted, &readout);
                }
            }
            CinemaAudioSubTab::MetaSounds => {
                let mut bx = x0;
                type SoundPreset = (&'static str, &'static str, fn() -> MetaSoundGraph);
                let presets: [SoundPreset; 4] = [
                    ("Laser", "Sci-Fi Laser", MetaSoundGraph::preset_sci_fi_laser),
                    (
                        "Cavern",
                        "Ambient Cavern Pad",
                        MetaSoundGraph::preset_ambient_cavern_pad,
                    ),
                    (
                        "Combat",
                        "Adaptive Combat Music",
                        MetaSoundGraph::preset_adaptive_combat_music,
                    ),
                    (
                        "Wind",
                        "Granular Wind",
                        MetaSoundGraph::preset_granular_wind,
                    ),
                ];
                for (label, name_key, ctor) in presets {
                    let bw = 62.0;
                    if bx + bw > max_x {
                        break;
                    }
                    let id = format!("cinaud.audio.preset.{label}");
                    if ui.button(
                        PanelId::Viewport,
                        &id,
                        Rect::new(bx, content_y, bw, 22.0),
                        label,
                        self.metasound.name == name_key,
                    ) {
                        self.metasound = ctor();
                        self.status = format!(
                            "MetaSounds loaded '{}' ({} nodes, {} edges)",
                            self.metasound.name,
                            self.metasound.nodes.len(),
                            self.metasound.edges.len()
                        );
                        changed = true;
                    }
                    bx += bw + 4.0;
                }

                let bw_dsp = 88.0;
                if bx + bw_dsp <= max_x
                    && ui.button(
                        PanelId::Viewport,
                        "cinaud.audio.render",
                        Rect::new(bx, content_y, bw_dsp, 22.0),
                        "Render DSP",
                        true,
                    )
                {
                    let _ = self.render_metasound_dsp();
                    changed = true;
                }

                if show_row2 && avail_w > 120.0 {
                    let readout = format!(
                        "DSP '{}' | nodes={} edges={} | last RMS={:.1} dBFS",
                        self.metasound.name,
                        self.metasound.nodes.len(),
                        self.metasound.edges.len(),
                        self.last_audio_rms_db
                    );
                    ui.label(x0, row2 + 4.0, ui.palette.text_muted, &readout);
                }
            }
            CinemaAudioSubTab::Gas => {
                let mut bx = x0;
                let bw_fb = 72.0;
                if bx + bw_fb <= max_x
                    && ui.button(
                        PanelId::Viewport,
                        "cinaud.gas.fireball",
                        Rect::new(bx, content_y, bw_fb, 22.0),
                        "Fireball",
                        false,
                    )
                {
                    self.activate_gas_ability("Fireball");
                    changed = true;
                }
                bx += bw_fb + 4.0;

                let bw_dash = 58.0;
                if bx + bw_dash <= max_x
                    && ui.button(
                        PanelId::Viewport,
                        "cinaud.gas.dash",
                        Rect::new(bx, content_y, bw_dash, 22.0),
                        "Dash",
                        false,
                    )
                {
                    self.activate_gas_ability("Dash");
                    changed = true;
                }
                bx += bw_dash + 4.0;

                let bw_heal = 58.0;
                if bx + bw_heal <= max_x
                    && ui.button(
                        PanelId::Viewport,
                        "cinaud.gas.heal",
                        Rect::new(bx, content_y, bw_heal, 22.0),
                        "Heal",
                        false,
                    )
                {
                    self.activate_gas_ability("HealPulse");
                    changed = true;
                }
                bx += bw_heal + 4.0;

                let bw_st = 104.0;
                if bx + bw_st <= max_x
                    && ui.button(
                        PanelId::Viewport,
                        "cinaud.gas.statetree",
                        Rect::new(bx, content_y, bw_st, 22.0),
                        "Eval StateTree",
                        true,
                    )
                {
                    self.eval_state_tree();
                    changed = true;
                }

                if show_row2 && avail_w > 120.0 {
                    let a = &self.gas.attributes;
                    let readout = format!(
                        "GAS HP={:.0}/{:.0} Mana={:.0} Stam={:.0} | fx={} tags={} | tree='{}'",
                        a.health,
                        a.max_health,
                        a.mana,
                        a.stamina,
                        self.gas.active_effects.len(),
                        self.gas.active_tags().len(),
                        self.state_tree.name
                    );
                    ui.label(x0, row2 + 4.0, ui.palette.text_muted, &readout);
                }
            }
            CinemaAudioSubTab::MassCrowd => {
                let mut bx = x0;
                let bw_step = 90.0;
                if bx + bw_step <= max_x
                    && ui.button(
                        PanelId::Viewport,
                        "cinaud.crowd.step",
                        Rect::new(bx, content_y, bw_step, 22.0),
                        "Step Crowd",
                        true,
                    )
                {
                    self.step_crowd();
                    changed = true;
                }
                bx += bw_step + 4.0;

                let bw_100k = 96.0;
                if bx + bw_100k <= max_x
                    && ui.button(
                        PanelId::Viewport,
                        "cinaud.crowd.100k",
                        Rect::new(bx, content_y, bw_100k, 22.0),
                        "100k Agents",
                        self.crowd.px.len() >= 100_000,
                    )
                {
                    self.scale_crowd_100k();
                    changed = true;
                }

                if show_row2 && avail_w > 120.0 {
                    let readout = if let Some(st) = self.last_crowd_stats {
                        format!(
                            "Crowd {} agents | LOD H={} M={} L={} | {:.2}ms | avg_spd={:.1}m/s",
                            st.agent_count,
                            st.active_high_lod,
                            st.active_med_lod,
                            st.active_low_lod,
                            st.step_ms,
                            st.avg_speed
                        )
                    } else {
                        format!(
                            "Crowd {} agents ready (SoA Rayon 3-tier LOD, extent={:.0}m)",
                            self.crowd.px.len(),
                            self.crowd.arena_half_extent
                        )
                    };
                    ui.label(x0, row2 + 4.0, ui.palette.text_muted, &readout);
                }
            }
            CinemaAudioSubTab::Sound => {}
            CinemaAudioSubTab::EtasNet => {
                let mut bx = x0;
                let bw_judge = 112.0;
                if bx + bw_judge <= max_x
                    && ui.button(
                        PanelId::Viewport,
                        "cinaud.etas.judge",
                        Rect::new(bx, content_y, bw_judge, 22.0),
                        "ETAS Judge 4ms",
                        true,
                    )
                {
                    self.etas_judge_4ms();
                    changed = true;
                }
                bx += bw_judge + 4.0;

                let bw_shard = 104.0;
                if bx + bw_shard <= max_x
                    && ui.button(
                        PanelId::Viewport,
                        "cinaud.etas.handoff",
                        Rect::new(bx, content_y, bw_shard, 22.0),
                        "Shard Handoff",
                        false,
                    )
                {
                    self.etas_shard_handoff();
                    changed = true;
                }
                bx += bw_shard + 4.0;

                let bw_cust = 102.0;
                if bx + bw_cust <= max_x
                    && ui.button(
                        PanelId::Viewport,
                        "cinaud.etas.custody",
                        Rect::new(bx, content_y, bw_cust, 22.0),
                        "Custody Move",
                        false,
                    )
                {
                    self.etas_custody_move();
                    changed = true;
                }

                if show_row2 && avail_w > 120.0 {
                    let digest = self.etas_digest_prefix();
                    let owner = self
                        .etas_custody
                        .owner_of(1001)
                        .unwrap_or(EtasCustodian::WorldService);
                    let readout = format!(
                        "ETAS v{ETAS_PROTOCOL_VERSION} | log={} | digest={digest} | epoch={} | item#1001={owner:?}",
                        self.etas_server.decision_log.len(),
                        self.etas_shards.epoch.0
                    );
                    ui.label(x0, row2 + 4.0, ui.palette.text_muted, &readout);
                }
            }
        }

        let status_y = bounds.bottom() - 18.0;
        if status_y > content_y + 18.0 && avail_w > 60.0 {
            ui.label(x0, status_y, ui.palette.text_muted, &self.status);
        }

        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cinema_audio_panel_exercises_all_six_subtabs() {
        let mut panel = CinemaAudioPanel {
            sequence: CinematicSequence::preset_car_chase(),
            ..Default::default()
        };

        // 1. Sequencer presets & evaluation
        let f_chase = panel.eval_sequencer_step(0.5);
        assert!(f_chase.fovy_deg > 0.0 && f_chase.focus_distance_m > 0.0);
        panel.sequence = CinematicSequence::preset_dialogue_closeups();
        let f_dlg = panel.eval_sequencer_step(0.5);
        assert!(f_dlg.fovy_deg.is_finite());
        panel.sequence = CinematicSequence::preset_hero_reveal();
        let _ = panel.eval_sequencer_step(0.5);
        assert!(panel.last_frame.is_some());

        // 2. Movie Render Queue (in-memory 4-frame job)
        panel.queue_mrq_4f();
        assert_eq!(panel.mrq.pending_count(), 1);
        let mrq_rep = panel.run_mrq_next().expect("MRQ job should succeed");
        assert_eq!(mrq_rep.frames_rendered, 4);
        assert!(panel.last_mrq.is_some());

        // 3. MetaSounds DSP presets & stereo render
        for graph in [
            MetaSoundGraph::preset_sci_fi_laser(),
            MetaSoundGraph::preset_ambient_cavern_pad(),
            MetaSoundGraph::preset_adaptive_combat_music(),
            MetaSoundGraph::preset_granular_wind(),
        ] {
            panel.metasound = graph;
            let rms_db = panel.render_metasound_dsp().expect("DSP render");
            assert!(rms_db.is_finite());
        }

        // 4. GAS abilities & StateTree evaluation
        assert!(panel.activate_gas_ability("Fireball"));
        assert!(panel.activate_gas_ability("Dash"));
        assert!(panel.activate_gas_ability("HealPulse"));
        panel.eval_state_tree();
        assert!(panel.status.contains("StateTree"));

        // 5. MassCrowd 10k default & 100k scaling
        assert_eq!(panel.crowd.px.len(), 10_000);
        let st_10k = panel.step_crowd();
        assert_eq!(st_10k.agent_count, 10_000);
        let st_100k = panel.scale_crowd_100k();
        assert_eq!(st_100k.agent_count, 100_000);

        // 6. ETAS v12 tickless judging, shard handoff & custody move
        panel.etas_judge_4ms();
        assert_eq!(panel.etas_server.decision_log.len(), 1);
        panel.etas_shard_handoff();
        assert_eq!(panel.etas_shards.epoch.0, 1);
        panel.etas_custody_move();
        assert_eq!(
            panel.etas_custody.owner_of(1001),
            Some(EtasCustodian::Shard(EtasShardId(1)))
        );
        assert!(panel.status.contains("ETAS v12"));

        // Verify tiny bounds short-circuit cleanly
        let mut tiny_ui = UiBuilder::new(1.0);
        assert!(!panel.render_panel(&mut tiny_ui, Rect::new(0.0, 0.0, 80.0, 60.0)));

        // Render every sub-tab cleanly at both desktop (640x240) and compact (180x110) bounds
        for tab in CinemaAudioSubTab::ALL {
            panel.sub_tab = tab;
            let mut ui = UiBuilder::new(1.0);
            let _ = panel.render_panel(&mut ui, Rect::new(10.0, 10.0, 640.0, 240.0));
            let _ = panel.render_panel(&mut ui, Rect::new(10.0, 10.0, 180.0, 110.0));
        }
    }
}
