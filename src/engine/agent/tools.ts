/** OpenAI/Anthropic-compatible tool definitions. Agents load these and call `aether.call`. */

export const AGENT_TOOLS = [
  {
    type: 'function' as const,
    function: {
      name: 'observe',
      description:
        'Cheap structured world read (prefer over screenshots). Prefer digest=true (schema-min rows + world_hash); delta=true for incremental loops.',
      x_aether_tip: 'Always observe({digest:true}) before mutating; use delta on subsequent loops.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          tag: { type: 'string', description: 'Optional tag filter (prop, ai, monolith, …)' },
          limit: { type: 'integer', minimum: 1, maximum: 64, default: 16 },
          digest: {
            type: 'boolean',
            default: false,
            description:
              'Schema-min digest: short keys, entity rows [id,name,x,z], coupled world_hash (h)',
          },
          delta: {
            type: 'boolean',
            default: false,
            description: 'With digest: return upserts/removes vs last digest (even smaller)',
          },
          compact: {
            type: 'boolean',
            default: false,
            description: 'Legacy mid-size (omit camera/accent/quality); prefer digest',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'build_win',
      description:
        'Compose a playable and prove the win in one call. Receipt is {n,w} only. build_win_tokens is schema plus receipt (≤12).',
      x_aether_tip: 'g is yard. Compose, possess, drive, and the win check stay inside.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: { g: { type: 'string', description: 'Goal, default yard' } },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'lane_win',
      description: 'Play to the goal and return {w,x}, the numeric win bit and the stopped x coordinate in tenths.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: { g: { type: 'string', description: 'Goal, default win' } },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'maya_connect',
      description:
        'MayaConnect: Maya→glTF seal/export/invoke/verify feeding GltfLatch. NOT Maya DCC sync panels. Sibling of BlenderConnect. op=seal|export|invoke|verify.',
      x_aether_tip:
        'Prefer maya_export one-shot. Or op=invoke with source=stub://hero or file://hero.ma.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          op: {
            type: 'string',
            enum: ['seal', 'export', 'invoke', 'verify'],
            default: 'seal',
          },
          id: { type: 'string', description: 'Binding id (seal)' },
          source: {
            type: 'string',
            description: 'ma|mb|stub|pack (seal) or stub:// / pack:// / file://.ma|.mb (export/invoke)',
          },
          mode: {
            type: 'string',
            enum: ['export', 'import', 'roundtrip'],
            default: 'export',
          },
          latch: { type: 'boolean', default: true },
          verify: { type: 'boolean', default: true },
          spawn: { type: 'boolean', default: true },
          mesh_hash: { type: 'string', description: 'Expected mesh_hash (verify)' },
          x: { type: 'number', default: 0 },
          y: { type: 'number', default: 0 },
          z: { type: 'number', default: 0 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'maya_export',
      description:
        'One-shot MayaConnect: stub/ma/mb → glTF → GltfLatch + mesh/world hash verify. Beats Maya→Unity FBX / Maya→UE Interchange panels.',
      x_aether_tip: 'source=stub://hero or file://hero.ma. Defaults latch+verify. Fixture proves seal without Maya install.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['source'],
        properties: {
          source: { type: 'string' },
          latch: { type: 'boolean', default: true },
          verify: { type: 'boolean', default: true },
          spawn: { type: 'boolean', default: true },
          x: { type: 'number', default: 0 },
          y: { type: 'number', default: 0 },
          z: { type: 'number', default: 0 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'zbrush_connect',
      description: 'Seal a ZBrush binding, load an export fixture, or observe its world hash.',
      x_aether_tip: 'Use zbrush_export with source=stub://hero for the one-shot fixture path.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          op: { type: 'string', enum: ['seal', 'export', 'invoke', 'verify'], default: 'seal' },
          id: { type: 'string', description: 'Binding ID for seal' },
          source: { type: 'string' },
          mode: { type: 'string', enum: ['export', 'import', 'roundtrip'], default: 'export' },
          latch: { type: 'boolean', default: true },
          verify: { type: 'boolean', default: true },
          spawn: { type: 'boolean', default: true },
          mesh_hash: { type: 'string' },
          x: { type: 'number', default: 0 },
          y: { type: 'number', default: 0 },
          z: { type: 'number', default: 0 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'zbrush_export',
      description: 'Load a glTF fixture for a ZBrush source and return mesh and world hashes.',
      x_aether_tip: 'source=stub://hero or file://hero.ztl. Latch, spawn, and verify default to true.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['source'],
        properties: {
          source: { type: 'string' },
          latch: { type: 'boolean', default: true },
          verify: { type: 'boolean', default: true },
          spawn: { type: 'boolean', default: true },
          x: { type: 'number', default: 0 },
          y: { type: 'number', default: 0 },
          z: { type: 'number', default: 0 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'exfil_latch',
      description:
        'ExfilLatch: extraction-route seal → exfil_hash. NOT UE/Unity exfil panels — agent exfil without exfil UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: {
            type: 'string',
            description: 'Exfil context id (e.g. lz1)',
          },
          route: {
            type: 'string',
            enum: ['roof', 'sewer', 'street'],
            default: 'street',
            description: 'Extraction route',
          },
          cover: {
            type: 'string',
            enum: ['none', 'smoke', 'dark'],
            default: 'none',
            description: 'Exfil cover',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'smoke_latch',
      description:
        'SmokeLatch: smoke seal (id+density+drift → smoke_hash). NOT UE/Unity smoke panels.',
      x_aether_tip:
        'One-shot smoke_hash seal — beats UE/Unity smoke panels (agent_smoke_latch beats_all).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'density', 'drift'],
        properties: {
          id: { type: 'string', description: 'Smoke action id' },
          density: { type: 'string', enum: ['thin', 'medium', 'thick'], description: 'density thin|medium|thick' },
          drift: { type: 'string', enum: ['still', 'light', 'heavy'], description: 'drift still|light|heavy' },
        },
      }
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'rappel_latch',
      description:
        'RappelLatch: rappel seal (id+height+speed → rappel_hash). NOT UE/Unity rappel panels.',
      x_aether_tip:
        'One-shot rappel_hash seal — beats UE/Unity rappel panels (agent_rappel_latch beats_all).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'height', 'speed'],
        properties: {
          id: { type: 'string', description: 'Rappel action id' },
          height: { type: 'string', enum: ['low', 'mid', 'high'], description: 'Height low|mid|high' },
          speed: { type: 'string', enum: ['slow', 'controlled', 'fast'], description: 'Speed slow|controlled|fast' },
        },
      }
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'flashbang_latch',
      description:
        'FlashbangLatch: flashbang seal (id+power+fuse → flashbang_hash). NOT UE/Unity stun panels.',
      x_aether_tip:
        'One-shot flashbang_hash seal — beats UE/Unity stun panels (agent_flashbang_latch beats_all).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'power', 'fuse'],
        properties: {
          id: { type: 'string', description: 'Flashbang action id' },
          power: {
            type: 'string',
            enum: ['low', 'standard', 'high'],
            description: 'Power low|standard|high',
          },
          fuse: {
            type: 'string',
            enum: ['short', 'medium', 'long'],
            description: 'Fuse short|medium|long',
          },
        },
      }
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'medevac_latch',
      description:
        'MedevacLatch: casualty extract seal (id+carry+priority → medevac_hash). NOT UE/Unity medevac panels.',
      x_aether_tip:
        'One-shot medevac_hash seal — beats UE/Unity medevac panels (agent_medevac_latch beats_all).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'carry', 'priority'],
        properties: {
          id: { type: 'string', description: 'Medevac action id' },
          carry: {
            type: 'string',
            enum: ['drag', 'litter', 'buddy'],
            description: 'Carry drag|litter|buddy',
          },
          priority: {
            type: 'string',
            enum: ['routine', 'urgent', 'critical'],
            description: 'Priority routine|urgent|critical',
          },
        },
      }
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'suppress_latch',
      description:
        'SuppressLatch: area-suppress recipe → suppress_hash. NOT UE/Unity suppress panels — id+volume+duration seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'volume', 'duration'],
        properties: {
          id: {
            type: 'string',
            description: 'Suppress context id',
          },
          volume: {
            type: 'string',
            enum: ['lane', 'zone', 'point'],
            description: 'Suppress volume',
          },
          duration: {
            type: 'string',
            enum: ['burst', 'sustained', 'long'],
            description: 'Suppress duration',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'decoy_latch',
      description:
        'DecoyLatch: decoy/dummy seal → decoy_hash. NOT UE/Unity decoy panels — agent id+kind+lifespan seal.',
      x_aether_tip:
        'One-shot decoy — id + kind + lifespan; verify decoy_hash; keeps agent_ease.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'kind', 'lifespan'],
        properties: {
          id: { type: 'string', description: 'Decoy id (e.g. d1)' },
          kind: {
            type: 'string',
            enum: ['hologram', 'dummy', 'audio'],
            description: 'Decoy kind',
          },
          lifespan: {
            type: 'string',
            enum: ['brief', 'medium', 'long'],
            description: 'Decoy lifespan',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'intercept_latch',
      description:
        'InterceptLatch: intercept/cut-off seal → intercept_hash. NOT UE/Unity intercept panels — agent intercept without intercept UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: {
            type: 'string',
            description: 'Intercept context id (e.g. route_b)',
          },
          vector: {
            type: 'string',
            enum: ['cut', 'pinch', 'chase'],
            default: 'cut',
            description: 'Intercept vector',
          },
          speed: {
            type: 'string',
            enum: ['walk', 'run', 'sprint'],
            default: 'run',
            description: 'Intercept speed',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'blender_connect',
      description:
        'BlenderConnect: headless Blender→glTF seal/export/invoke/verify feeding GltfLatch. NOT Unity/Unreal DCC sync panels. op=seal|export|invoke|verify.',
      x_aether_tip:
        'Prefer blender_export one-shot. Or op=invoke with source=file://hero.blend for export→latch→hash verify.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          op: {
            type: 'string',
            enum: ['seal', 'export', 'invoke', 'verify'],
            default: 'seal',
          },
          id: { type: 'string', description: 'Binding id (seal)' },
          source: {
            type: 'string',
            description: 'blend|gltf|pack (seal) or file:// / stub:// / pack:// path (export/invoke)',
          },
          mode: {
            type: 'string',
            enum: ['export', 'import', 'roundtrip'],
            default: 'export',
          },
          scene: { type: 'string', default: 'Scene' },
          format: { type: 'string', enum: ['gltf', 'glb'], default: 'gltf' },
          latch: { type: 'boolean', default: true },
          verify: { type: 'boolean', default: true },
          spawn: { type: 'boolean', default: true },
          mesh_hash: { type: 'string', description: 'Expected mesh_hash (verify)' },
          x: { type: 'number', default: 0 },
          y: { type: 'number', default: 0 },
          z: { type: 'number', default: 0 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'blender_export',
      description:
        'One-shot BlenderConnect: bpy CLI or stub→fixture glTF → GltfLatch + mesh/world hash verify. Beats Unity FBX / UE Interchange multi-step panels.',
      x_aether_tip: 'source=file://hero.blend (or stub://). Defaults latch+verify. Set AETHER_BLENDER=1 for real bpy.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['source'],
        properties: {
          source: { type: 'string' },
          scene: { type: 'string', default: 'Scene' },
          format: { type: 'string', enum: ['gltf', 'glb'], default: 'gltf' },
          latch: { type: 'boolean', default: true },
          verify: { type: 'boolean', default: true },
          spawn: { type: 'boolean', default: true },
          x: { type: 'number', default: 0 },
          y: { type: 'number', default: 0 },
          z: { type: 'number', default: 0 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'hackdoor_latch',
      description:
        'HackdoorLatch: door-hack seal → hackdoor_hash. NOT UE/Unity hack panels — agent id+method+noise seal.',
      x_aether_tip:
        'One-shot door hack — id + method + noise; verify hackdoor_hash; keeps agent_ease.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'method', 'noise'],
        properties: {
          id: { type: 'string', description: 'Door id (e.g. door_x)' },
          method: {
            type: 'string',
            enum: ['spike', 'spoof', 'brute'],
            description: 'Hack method',
          },
          noise: {
            type: 'string',
            enum: ['silent', 'low', 'loud'],
            description: 'Noise level',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'evac_latch',
      description:
        'EvacLatch: civilian-evac seal → evac_hash. NOT UE/Unity evac panels — agent evac without evac UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: {
            type: 'string',
            description: 'Evac context id (e.g. civ_1)',
          },
          route: {
            type: 'string',
            enum: ['main', 'alt', 'rooftop'],
            default: 'main',
            description: 'Evacuation route',
          },
          urgency: {
            type: 'string',
            enum: ['calm', 'urgent', 'critical'],
            default: 'calm',
            description: 'Evac urgency',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'drone_latch',
      description:
        'DroneLatch: recon-drone seal (id+flight+feed → drone_hash). NOT UE/Unity drone panels.',
      x_aether_tip:
        'One-shot drone_hash seal — beats UE/Unity drone panels (agent_drone_latch beats_all).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'flight', 'feed'],
        properties: {
          id: { type: 'string', description: 'Drone action id' },
          flight: {
            type: 'string',
            enum: ['hover', 'orbit', 'trail'],
            description: 'Flight hover|orbit|trail',
          },
          feed: {
            type: 'string',
            enum: ['video', 'thermal', 'scan'],
            description: 'Feed video|thermal|scan',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'lockdown_latch',
      description:
        'LockdownLatch: area lockdown recipe → lockdown_hash. NOT UE/Unity lockdown panels — id+scope+level seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'scope', 'level'],
        properties: {
          id: {
            type: 'string',
            description: 'Lockdown context id',
          },
          scope: {
            type: 'string',
            enum: ['room', 'floor', 'wing'],
            description: 'Lockdown area scope',
          },
          level: {
            type: 'string',
            enum: ['soft', 'hard', 'total'],
            description: 'Lockdown intensity',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'recon_latch',
      description:
        'ReconLatch: recon sweep seal (id+path+stealth → recon_hash). NOT UE/Unity recon panels.',
      x_aether_tip:
        'One-shot recon_hash seal — beats UE/Unity recon panels (agent_recon_latch beats_all).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'path', 'stealth'],
        properties: {
          id: { type: 'string', description: 'Recon action id' },
          path: {
            type: 'string',
            enum: ['loop', 'spoke', 'ridge'],
            description: 'Path loop|spoke|ridge',
          },
          stealth: {
            type: 'string',
            enum: ['ghost', 'quiet', 'open'],
            description: 'Stealth ghost|quiet|open',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'interrogate_latch',
      description:
        'InterrogateLatch: interrogate seal → interrogate_hash. NOT UE/Unity dialogue-force panels — agent id+tone+leverage seal.',
      x_aether_tip:
        'One-shot interrogate — id + tone + leverage; verify interrogate_hash; keeps agent_ease.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'tone', 'leverage'],
        properties: {
          id: { type: 'string', description: 'Interrogate id (e.g. captive_2)' },
          tone: {
            type: 'string',
            enum: ['calm', 'harsh', 'bluff'],
            description: 'Interrogation tone',
          },
          leverage: {
            type: 'string',
            enum: ['evidence', 'threat', 'deal'],
            description: 'Leverage type',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'escort_latch',
      description:
        'EscortLatch: escort/protect seal → escort_hash. NOT UE/Unity escort panels — agent escort without escort UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: {
            type: 'string',
            description: 'Escort context id (e.g. vip_1)',
          },
          stance: {
            type: 'string',
            enum: ['close', 'loose', 'rear'],
            default: 'close',
            description: 'Escort stance',
          },
          range: {
            type: 'string',
            enum: ['near', 'mid', 'far'],
            default: 'near',
            description: 'Escort range band',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'fortify_latch',
      description:
        'FortifyLatch: barricade recipe → fortify_hash. NOT UE/Unity fortify panels — id+piece+strength seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'piece', 'strength'],
        properties: {
          id: {
            type: 'string',
            description: 'Fortify context id',
          },
          piece: {
            type: 'string',
            enum: ['sandbag', 'board', 'wire'],
            description: 'Barricade piece',
          },
          strength: {
            type: 'string',
            enum: ['light', 'medium', 'heavy'],
            description: 'Fortify strength',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'trap_latch',
      description:
        'TrapLatch: trap/place seal (id+kind+arm → trap_hash). NOT UE/Unity trap panels.',
      x_aether_tip:
        'One-shot trap_hash seal — beats UE/Unity trap panels (agent_trap_latch beats_all).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'kind', 'arm'],
        properties: {
          id: { type: 'string', description: 'Trap action id' },
          kind: {
            type: 'string',
            enum: ['mine', 'snare', 'claymore'],
            description: 'Kind mine|snare|claymore',
          },
          arm: {
            type: 'string',
            enum: ['instant', 'delay', 'trip'],
            description: 'Arm instant|delay|trip',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'ambush_latch',
      description:
        'AmbushLatch: ambush setup seal → ambush_hash. NOT UE/Unity ambush AI panels — agent id+setup+trigger seal.',
      x_aether_tip:
        'One-shot ambush — id + setup + trigger; verify ambush_hash; keeps agent_ease.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'setup', 'trigger'],
        properties: {
          id: { type: 'string', description: 'Ambush id (e.g. choke_1)' },
          setup: {
            type: 'string',
            enum: ['L', 'V', 'linear'],
            description: 'Ambush setup shape',
          },
          trigger: {
            type: 'string',
            enum: ['contact', 'timer', 'signal'],
            description: 'Fire trigger',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'resupply_latch',
      description:
        'ResupplyLatch: kit resupply recipe → resupply_hash. NOT UE/Unity resupply panels — id+kit+source seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'kit', 'source'],
        properties: {
          id: {
            type: 'string',
            description: 'Resupply context id',
          },
          kit: {
            type: 'string',
            enum: ['ammo', 'med', 'full'],
            description: 'Kit type',
          },
          source: {
            type: 'string',
            enum: ['crate', 'ally', 'cache'],
            description: 'Resupply source',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'rally_latch',
      description:
        'RallyLatch: squad rally seal (id+form+hold → rally_hash). NOT UE/Unity rally panels.',
      x_aether_tip:
        'One-shot rally_hash seal — beats UE/Unity rally panels (agent_rally_latch beats_all).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'form', 'hold'],
        properties: {
          id: { type: 'string', description: 'Rally action id' },
          form: {
            type: 'string',
            enum: ['tight', 'loose', 'line'],
            description: 'Form tight|loose|line',
          },
          hold: {
            type: 'string',
            enum: ['brief', 'hold', 'move'],
            description: 'Hold brief|hold|move',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'clear_latch',
      description:
        'ClearLatch: room-clear seal → clear_hash. NOT UE/Unity CQB panels — agent room clear without CQB UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: {
            type: 'string',
            description: 'Clear context id (e.g. room_b)',
          },
          pattern: {
            type: 'string',
            enum: ['pie', 'stack', 'cross'],
            default: 'pie',
            description: 'Clear pattern',
          },
          pace: {
            type: 'string',
            enum: ['slow', 'normal', 'fast'],
            default: 'normal',
            description: 'Clear pace',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'overwatch_latch',
      description:
        'OverwatchLatch: overwatch hold seal → overwatch_hash. NOT UE/Unity overwatch panels — agent id+arc+trigger seal.',
      x_aether_tip:
        'One-shot overwatch — id + arc + trigger; verify overwatch_hash; keeps agent_ease.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'arc', 'trigger'],
        properties: {
          id: { type: 'string', description: 'Overwatch id (e.g. hall_ow)' },
          arc: {
            type: 'string',
            enum: ['narrow', 'wide', 'door'],
            description: 'Watch arc',
          },
          trigger: {
            type: 'string',
            enum: ['sight', 'sound', 'timer'],
            description: 'Fire trigger',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'flank_latch',
      description:
        'FlankLatch: flank-route seal (id+side+pace → flank_hash). NOT UE/Unity flank AI panels.',
      x_aether_tip:
        'One-shot flank_hash seal — beats UE/Unity flank AI panels (agent_flank_latch beats_all).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'side', 'pace'],
        properties: {
          id: { type: 'string', description: 'Flank action id' },
          side: {
            type: 'string',
            enum: ['left', 'right', 'wide'],
            description: 'Side left|right|wide',
          },
          pace: {
            type: 'string',
            enum: ['crawl', 'jog', 'sprint'],
            description: 'Pace crawl|jog|sprint',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'takedown_latch',
      description:
        'TakedownLatch: stealth takedown recipe → takedown_hash. NOT UE/Unity stealth-kill panels — id+approach+lethal seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'approach', 'lethal'],
        properties: {
          id: {
            type: 'string',
            description: 'Takedown target/context id',
          },
          approach: {
            type: 'string',
            enum: ['rear', 'ledge', 'cover'],
            description: 'Approach vector',
          },
          lethal: {
            type: 'string',
            enum: ['nonlethal', 'lethal'],
            description: 'Lethality mode',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'breach_latch',
      description:
        'BreachLatch: door-breach seal → breach_hash. NOT UE/Unity breach panels — agent breach without breach UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: {
            type: 'string',
            description: 'Breach context id (e.g. door_a)',
          },
          method: {
            type: 'string',
            enum: ['kick', 'charge', 'flash'],
            default: 'kick',
            description: 'Breach method',
          },
          side: {
            type: 'string',
            enum: ['hinge', 'latch', 'center'],
            default: 'latch',
            description: 'Door side to hit',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'snipe_latch',
      description:
        'SnipeLatch: long-range aim seal → snipe_hash. NOT UE Sniper / Unity scope panels — agent id+range+hold seal.',
      x_aether_tip:
        'One-shot snipe — id + range + hold; verify snipe_hash; keeps agent_ease.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'range', 'hold'],
        properties: {
          id: { type: 'string', description: 'Snipe id (e.g. yard_snipe)' },
          range: {
            type: 'string',
            enum: ['mid', 'long', 'extreme'],
            description: 'Engagement range',
          },
          hold: {
            type: 'string',
            enum: ['breath', 'brace', 'prone'],
            description: 'Stability hold',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'shield_latch',
      description:
        'ShieldLatch: ballistic shield recipe → shield_hash. NOT UE Shield / Unity block panels — id+raise+angle seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'raise', 'angle'],
        properties: {
          id: {
            type: 'string',
            description: 'Shield context id',
          },
          raise: {
            type: 'string',
            enum: ['up', 'half', 'down'],
            description: 'Shield raise height',
          },
          angle: {
            type: 'string',
            enum: ['front', 'left', 'right'],
            description: 'Shield facing angle',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'spot_latch',
      description:
        'SpotLatch: spot/callout seal → spot_hash. NOT UE Spot / Unity ping panels — agent spot without ping UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'target_key'],
        properties: {
          id: {
            type: 'string',
            description: 'Spot context id (e.g. yard_spot)',
          },
          target_key: {
            type: 'string',
            description: 'Target key (e.g. enemy.a)',
          },
          urgency: {
            type: 'string',
            enum: ['soft', 'normal', 'urgent'],
            default: 'normal',
            description: 'Callout urgency',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'burst_latch',
      description:
        'BurstLatch: burst-fire seal (id+count+cadence → burst_hash). NOT UE Burst / Unity firemode panels.',
      x_aether_tip:
        'One-shot burst_hash seal — beats UE Burst / Unity firemode panels (agent_burst_latch beats_all).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'count', 'cadence'],
        properties: {
          id: { type: 'string', description: 'Burst action id' },
          count: {
            type: 'string',
            enum: ['2', '3', '5'],
            description: 'Burst count 2|3|5',
          },
          cadence: {
            type: 'string',
            enum: ['tight', 'normal', 'loose'],
            description: 'Cadence tight|normal|loose',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'dive_latch',
      description:
        'DiveLatch: combat dive seal → dive_hash. NOT UE Dive / Unity dive panels — agent id+direction+land seal.',
      x_aether_tip:
        'One-shot dive — id + direction + land; verify dive_hash; keeps agent_ease.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'direction', 'land'],
        properties: {
          id: { type: 'string', description: 'Dive id (e.g. yard_dive)' },
          direction: {
            type: 'string',
            enum: ['forward', 'left', 'right', 'back'],
            description: 'Dive direction',
          },
          land: {
            type: 'string',
            enum: ['prone', 'kneel', 'stand'],
            description: 'Landing pose',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'jam_latch',
      description:
        'JamLatch: weapon jam recipe → jam_hash. NOT UE Jam / Unity malfunction panels — id+severity+clear seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'severity', 'clear'],
        properties: {
          id: {
            type: 'string',
            description: 'Jam context id',
          },
          severity: {
            type: 'string',
            enum: ['soft', 'hard', 'fail'],
            description: 'Jam severity',
          },
          clear: {
            type: 'string',
            enum: ['tap', 'rack', 'field'],
            description: 'Clear method',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'recover_latch',
      description:
        'RecoverLatch: get-up/recover seal → recover_hash. NOT UE Recover / Unity stun panels — agent recover without stun UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: {
            type: 'string',
            description: 'Recover context id (e.g. yard_rec)',
          },
          from: {
            type: 'string',
            enum: ['prone', 'stun', 'ragdoll'],
            default: 'stun',
            description: 'State to recover from',
          },
          speed: {
            type: 'string',
            enum: ['slow', 'normal', 'fast'],
            default: 'normal',
            description: 'Recover speed',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'cover_fire_latch',
      description:
        'CoverFireLatch: suppressing fire seal (id+zone_key+density → cover_fire_hash). NOT UE Suppress / Unity cover-fire panels.',
      x_aether_tip:
        'One-shot cover_fire_hash seal — beats UE Suppress / Unity cover-fire panels (agent_cover_fire_latch beats_all).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'zone_key', 'density'],
        properties: {
          id: { type: 'string', description: 'Cover-fire action id' },
          zone_key: { type: 'string', description: 'Suppression zone key' },
          density: {
            type: 'string',
            enum: ['light', 'heavy', 'wall'],
            description: 'Density light|heavy|wall',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'steady_latch',
      description:
        'SteadyLatch: steady-aim seal → steady_hash. NOT UE Steady / Unity breath panels — agent steady aim without breath UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: {
            type: 'string',
            description: 'Steady-aim context id (e.g. yard_steady)',
          },
          hold: {
            type: 'string',
            enum: ['tap', 'hold', 'lock'],
            default: 'hold',
            description: 'Steady hold mode',
          },
          sway: {
            type: 'string',
            enum: ['wide', 'narrow', 'still'],
            default: 'narrow',
            description: 'Aim sway band',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'strafe_latch',
      description:
        'StrafeLatch: strafe recipe → strafe_hash. NOT UE Strafe / Unity move panels — id+side+pace seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'side', 'pace'],
        properties: {
          id: {
            type: 'string',
            description: 'Strafe context id',
          },
          side: {
            type: 'string',
            enum: ['left', 'right', 'both'],
            description: 'Strafe side',
          },
          pace: {
            type: 'string',
            enum: ['walk', 'run', 'sprint'],
            description: 'Strafe pace',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'vault_up_latch',
      description:
        'VaultUpLatch: vault-up seal (id+ledge_key+speed → vault_up_hash). NOT UE Vault / Unity climb panels. Distinct from vault_latch.',
      x_aether_tip:
        'One-shot vault_up_hash seal — beats UE Vault / Unity climb panels (agent_vault_up_latch beats_all).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'ledge_key', 'speed'],
        properties: {
          id: { type: 'string', description: 'Vault-up action id' },
          ledge_key: { type: 'string', description: 'Ledge key to vault onto' },
          speed: {
            type: 'string',
            enum: ['slow', 'normal', 'fast'],
            description: 'Speed slow|normal|fast',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'stance_latch',
      description:
        'StanceLatch: combat stance seal → stance_hash. NOT UE Stance / Unity pose panels — agent id+pose+ready seal.',
      x_aether_tip:
        'One-shot stance — id + pose + ready; verify stance_hash; keeps agent_ease.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'pose', 'ready'],
        properties: {
          id: { type: 'string', description: 'Stance id (e.g. yard_stance)' },
          pose: {
            type: 'string',
            enum: ['neutral', 'aggressive', 'defensive'],
            description: 'Combat pose',
          },
          ready: {
            type: 'string',
            enum: ['loose', 'guard', 'set'],
            description: 'Ready level',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'peek_latch',
      description:
        'PeekLatch: lean/peek seal → peek_hash. NOT UE/Unity peek panels — agent peek without peek UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: {
            type: 'string',
            description: 'Peek context id (e.g. peek1)',
          },
          side: {
            type: 'string',
            enum: ['left', 'right', 'up'],
            default: 'left',
            description: 'Peek side',
          },
          depth: {
            type: 'string',
            enum: ['shallow', 'deep', 'blind'],
            default: 'shallow',
            description: 'Peek depth',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'prone_latch',
      description:
        'ProneLatch: prone/crawl seal (id+posture+crawl → prone_hash). NOT UE Prone / Unity stance panels.',
      x_aether_tip:
        'One-shot prone_hash seal — beats UE Prone / Unity stance panels (agent_prone_latch beats_all).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'posture', 'crawl'],
        properties: {
          id: { type: 'string', description: 'Prone action id' },
          posture: {
            type: 'string',
            enum: ['up', 'down', 'low'],
            description: 'Posture up|down|low',
          },
          crawl: {
            type: 'string',
            enum: ['still', 'slow', 'fast'],
            description: 'Crawl still|slow|fast',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'holster_latch',
      description:
        'HolsterLatch: holster/draw recipe → holster_hash. NOT UE Holster / Unity equip panels — id+weapon_key+action seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'weapon_key', 'action'],
        properties: {
          id: {
            type: 'string',
            description: 'Holster context id',
          },
          weapon_key: {
            type: 'string',
            description: 'Weapon key to draw/holster/swap',
          },
          action: {
            type: 'string',
            enum: ['draw', 'holster', 'swap'],
            description: 'Holster action',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'ragdoll_latch',
      description:
        'RagdollLatch: ragdoll seal → ragdoll_hash. NOT UE Ragdoll / Unity puppet panels — agent id+mode+blend seal.',
      x_aether_tip:
        'One-shot ragdoll — id + mode + blend; verify ragdoll_hash; keeps agent_ease.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'mode', 'blend'],
        properties: {
          id: { type: 'string', description: 'Ragdoll id (e.g. yard_rag)' },
          mode: {
            type: 'string',
            enum: ['full', 'partial', 'getup'],
            description: 'Ragdoll mode',
          },
          blend: {
            type: 'string',
            enum: ['snap', 'smooth', 'driven'],
            description: 'Blend style',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'blind_latch',
      description:
        'BlindLatch: blindfire seal → blind_hash. NOT UE BlindFire / Unity hipfire panels — agent blindfire without hipfire UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: {
            type: 'string',
            description: 'Blindfire context id (e.g. yard_blind)',
          },
          side: {
            type: 'string',
            enum: ['left', 'right', 'over'],
            default: 'over',
            description: 'Blindfire side',
          },
          accuracy: {
            type: 'string',
            enum: ['wild', 'spread', 'trained'],
            default: 'spread',
            description: 'Blindfire accuracy band',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'finisher_latch',
      description:
        'FinisherLatch: finisher seal → finisher_hash. NOT UE Finisher / Unity execute panels — agent id+style+from seal.',
      x_aether_tip:
        'One-shot finisher — id + style + from; verify finisher_hash; keeps agent_ease.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'style', 'from'],
        properties: {
          id: { type: 'string', description: 'Finisher id (e.g. yard_fin)' },
          style: {
            type: 'string',
            enum: ['stealth', 'stun', 'aerial'],
            description: 'Finisher style',
          },
          from: {
            type: 'string',
            enum: ['front', 'back', 'above'],
            description: 'Approach direction',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'charge_latch',
      description:
        'ChargeLatch: charge/rush recipe → charge_hash. NOT UE Charge / Unity rush panels — id+distance+impact seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'distance', 'impact'],
        properties: {
          id: {
            type: 'string',
            description: 'Charge context id',
          },
          distance: {
            type: 'string',
            enum: ['short', 'medium', 'long'],
            description: 'Charge distance',
          },
          impact: {
            type: 'string',
            enum: ['soft', 'hard', 'break'],
            description: 'Impact style',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'pin_latch',
      description:
        'PinLatch: pin/hold seal (id+hold+escape → pin_hash). NOT UE Pin / Unity grapple panels.',
      x_aether_tip:
        'One-shot pin_hash seal — beats UE Pin / Unity grapple panels (agent_pin_latch beats_all).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'hold', 'escape'],
        properties: {
          id: { type: 'string', description: 'Pin action id' },
          hold: {
            type: 'string',
            enum: ['ground', 'wall', 'choke'],
            description: 'Hold ground|wall|choke',
          },
          escape: {
            type: 'string',
            enum: ['mash', 'timing', 'strength'],
            description: 'Escape mash|timing|strength',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'foot_latch',
      description:
        'FootLatch: footstep/surface seal → foot_hash. NOT UE Footstep / Unity surface panels — agent footsteps without surface UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: {
            type: 'string',
            description: 'Footstep context id (e.g. yard_step)',
          },
          surface: {
            type: 'string',
            enum: ['stone', 'dirt', 'metal', 'wood', 'water'],
            default: 'stone',
            description: 'Surface material',
          },
          weight: {
            type: 'string',
            enum: ['light', 'normal', 'heavy'],
            default: 'normal',
            description: 'Step weight',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'whistle_latch',
      description:
        'WhistleLatch: whistle/call seal (id+call+range → whistle_hash). NOT UE Whistle / Unity callout panels.',
      x_aether_tip:
        'One-shot whistle_hash seal — beats UE Whistle / Unity callout panels (agent_whistle_latch beats_all).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'call', 'range'],
        properties: {
          id: { type: 'string', description: 'Whistle action id' },
          call: {
            type: 'string',
            enum: ['short', 'long', 'pattern'],
            description: 'Call short|long|pattern',
          },
          range: {
            type: 'string',
            enum: ['near', 'mid', 'far'],
            description: 'Range near|mid|far',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'counter_latch',
      description:
        'CounterLatch: counter/riposte seal → counter_hash. NOT UE Counter / Unity combat panels — agent id+window+style seal.',
      x_aether_tip:
        'One-shot counter — id + window + style; verify counter_hash; keeps agent_ease.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'window', 'style'],
        properties: {
          id: { type: 'string', description: 'Counter id (e.g. yard_ctr)' },
          window: {
            type: 'string',
            enum: ['tight', 'normal', 'wide'],
            description: 'Timing window',
          },
          style: {
            type: 'string',
            enum: ['riposte', 'deflect', 'throw'],
            description: 'Counter style',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'scope_latch',
      description:
        'ScopeLatch: optic/scope recipe → scope_hash. NOT UE Scope / Unity optic panels — id+zoom+reticle seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'zoom', 'reticle'],
        properties: {
          id: {
            type: 'string',
            description: 'Scope context id',
          },
          zoom: {
            type: 'string',
            enum: ['1x', '2x', '4x', '8x'],
            description: 'Zoom level',
          },
          reticle: {
            type: 'string',
            enum: ['dot', 'cross', 'holo'],
            description: 'Reticle style',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'breath_latch',
      description:
        'BreathLatch: breath-hold seal → breath_hash. NOT UE Breath / Unity stamina panels — agent breath-hold without stamina UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: {
            type: 'string',
            description: 'Breath context id (e.g. yard_dive)',
          },
          mode: {
            type: 'string',
            enum: ['hold', 'release', 'sip'],
            default: 'hold',
            description: 'Breath mode',
          },
          capacity: {
            type: 'string',
            enum: ['short', 'normal', 'deep'],
            default: 'normal',
            description: 'Lung capacity band',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'mantle_latch',
      description:
        'MantleLatch: mantle/ledge seal (id+ledge_key+height → mantle_hash). NOT UE Mantle / Unity vault panels.',
      x_aether_tip:
        'One-shot mantle_hash seal — beats UE Mantle / Unity vault panels (agent_mantle_latch beats_all).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'ledge_key', 'height'],
        properties: {
          id: { type: 'string', description: 'Mantle action id' },
          ledge_key: { type: 'string', description: 'Ledge/surface key' },
          height: {
            type: 'string',
            enum: ['low', 'mid', 'high'],
            description: 'Height low|mid|high',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'dual_latch',
      description:
        'DualLatch: dual-wield seal → dual_hash. NOT UE DualWield / Unity dual panels — agent id+primary+secondary seal.',
      x_aether_tip:
        'One-shot dual — id + primary + secondary; verify dual_hash; keeps agent_ease.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'primary', 'secondary'],
        properties: {
          id: { type: 'string', description: 'Dual id (e.g. yard_dual)' },
          primary: {
            type: 'string',
            description: 'Primary weapon key (e.g. w.pistol)',
          },
          secondary: {
            type: 'string',
            description: 'Secondary weapon key (e.g. w.knife)',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'flash_latch',
      description:
        'FlashLatch: flashlight recipe → flash_hash. NOT UE Flashlight / Unity light panels — id+power+color seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'power', 'color'],
        properties: {
          id: {
            type: 'string',
            description: 'Flashlight context id',
          },
          power: {
            type: 'string',
            enum: ['off', 'low', 'high'],
            description: 'Power level',
          },
          color: {
            type: 'string',
            enum: ['white', 'warm', 'uv'],
            description: 'Beam color',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'carry_latch',
      description:
        'CarryLatch: carry/pickup seal → carry_hash. NOT UE Carry / Unity pickup panels — agent carry without pickup UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'item_key'],
        properties: {
          id: {
            type: 'string',
            description: 'Carry context id (e.g. yard_box)',
          },
          item_key: {
            type: 'string',
            description: 'Item resource key (e.g. prop.crate)',
          },
          grip: {
            type: 'string',
            enum: ['one_hand', 'two_hand', 'shoulder'],
            default: 'one_hand',
            description: 'Carry grip',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'wallrun_latch',
      description:
        'WallrunLatch: wall-run seal (id+wall_key+side → wallrun_hash). NOT UE WallRun / Unity parkour panels.',
      x_aether_tip:
        'One-shot wallrun_hash seal — beats UE WallRun / Unity parkour panels (agent_wallrun_latch beats_all).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'wall_key', 'side'],
        properties: {
          id: { type: 'string', description: 'Wallrun action id' },
          wall_key: { type: 'string', description: 'Wall/surface key' },
          side: {
            type: 'string',
            enum: ['left', 'right', 'any'],
            description: 'Side left|right|any',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'zip_latch',
      description:
        'ZipLatch: zipline seal → zip_hash. NOT UE Zipline / Unity cable panels — agent id+line_key+speed seal.',
      x_aether_tip:
        'One-shot zip — id + line_key + speed; verify zip_hash; keeps agent_ease.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'line_key', 'speed'],
        properties: {
          id: { type: 'string', description: 'Zip id (e.g. yard_zip)' },
          line_key: {
            type: 'string',
            description: 'Line key (e.g. line.a)',
          },
          speed: {
            type: 'string',
            enum: ['slow', 'normal', 'fast'],
            description: 'Travel speed',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'brace_latch',
      description:
        'BraceLatch: weapon brace recipe → brace_hash. NOT UE Brace / Unity stability panels — id+support+stability seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'support', 'stability'],
        properties: {
          id: {
            type: 'string',
            description: 'Brace context id',
          },
          support: {
            type: 'string',
            enum: ['hip', 'shoulder', 'bipod', 'wall'],
            description: 'Brace support',
          },
          stability: {
            type: 'string',
            enum: ['loose', 'steady', 'locked'],
            description: 'Stability level',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'hack_latch',
      description:
        'HackLatch: hack/breach seal → hack_hash. NOT UE Hack / Unity minigame panels — agent breach without minigame UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'target_key'],
        properties: {
          id: {
            type: 'string',
            description: 'Hack context id (e.g. yard_term)',
          },
          target_key: {
            type: 'string',
            description: 'Target resource key (e.g. prop.term)',
          },
          difficulty: {
            type: 'string',
            enum: ['easy', 'normal', 'hard', 'elite'],
            default: 'normal',
            description: 'Breach difficulty',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'lean_latch',
      description:
        'LeanLatch: cover lean seal (id+side+amount → lean_hash). NOT UE Lean / Unity peek panels.',
      x_aether_tip:
        'One-shot lean_hash seal — beats UE Lean / Unity peek panels (agent_lean_latch beats_all).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'side', 'amount'],
        properties: {
          id: { type: 'string', description: 'Lean action id' },
          side: {
            type: 'string',
            enum: ['left', 'right', 'up'],
            description: 'Side left|right|up',
          },
          amount: {
            type: 'string',
            enum: ['peek', 'half', 'full'],
            description: 'Amount peek|half|full',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'scan_latch',
      description:
        'ScanLatch: scan/reveal seal → scan_hash. NOT UE Scan / Unity reveal panels — agent id+radius_key+filter seal.',
      x_aether_tip:
        'One-shot scan — id + radius_key + filter; verify scan_hash; keeps agent_ease.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'radius_key', 'filter'],
        properties: {
          id: { type: 'string', description: 'Scan id (e.g. yard_pulse)' },
          radius_key: {
            type: 'string',
            description: 'Radius key (e.g. rad.near)',
          },
          filter: {
            type: 'string',
            enum: ['all', 'enemy', 'loot', 'quest'],
            description: 'Scan filter',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'pierce_latch',
      description:
        'PierceLatch: pierce ammo recipe → pierce_hash. NOT UE Pierce / Unity penetration panels — id+ammo_key+grade seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'ammo_key', 'grade'],
        properties: {
          id: {
            type: 'string',
            description: 'Pierce context id',
          },
          ammo_key: {
            type: 'string',
            description: 'Ammo key',
          },
          grade: {
            type: 'string',
            enum: ['soft', 'hard', 'ap', 'hollow'],
            description: 'Penetration grade',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'crouch_latch',
      description:
        'CrouchLatch: crouch/prone seal (id+stance+hold → crouch_hash). NOT UE Crouch / Unity stance panels.',
      x_aether_tip:
        'One-shot crouch_hash seal — beats UE Crouch / Unity stance panels (agent_crouch_latch beats_all).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'stance', 'hold'],
        properties: {
          id: { type: 'string', description: 'Stance action id' },
          stance: {
            type: 'string',
            enum: ['stand', 'crouch', 'prone'],
            description: 'Stance stand|crouch|prone',
          },
          hold: {
            type: 'string',
            enum: ['tap', 'hold', 'toggle'],
            description: 'Input mode tap|hold|toggle',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'interact_latch',
      description:
        'InteractLatch: use/interact recipe → interact_hash. NOT UE Interact / Unity Use panels — id+target_key+verb seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'target_key', 'verb'],
        properties: {
          id: {
            type: 'string',
            description: 'Interact context id',
          },
          target_key: {
            type: 'string',
            description: 'Interactable target key',
          },
          verb: {
            type: 'string',
            enum: ['use', 'open', 'talk', 'pickup', 'hack'],
            description: 'Interact verb',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'throw_latch',
      description:
        'ThrowLatch: throw/lob seal → throw_hash. NOT UE Throw / Unity projectile panels — agent id+item_key+arc seal.',
      x_aether_tip:
        'One-shot throw — id + item_key + arc; verify throw_hash; keeps agent_ease.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'item_key', 'arc'],
        properties: {
          id: { type: 'string', description: 'Throw id (e.g. yard_nade)' },
          item_key: {
            type: 'string',
            description: 'Item key (e.g. item.grenade)',
          },
          arc: {
            type: 'string',
            enum: ['lob', 'flat', 'bounce', 'cook'],
            description: 'Throw arc',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'vault_latch',
      description:
        'VaultLatch: vault-over seal (id+obstacle_key+height → vault_hash). NOT UE Vault / Unity obstacle panels.',
      x_aether_tip:
        'One-shot vault_hash seal — beats UE Vault / Unity obstacle panels (agent_vault_latch beats_all).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'obstacle_key', 'height'],
        properties: {
          id: { type: 'string', description: 'Vault action id' },
          obstacle_key: { type: 'string', description: 'Obstacle key' },
          height: {
            type: 'string',
            enum: ['low', 'mid', 'high', 'ledge'],
            description: 'Height low|mid|high|ledge',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'sprint_latch',
      description:
        'SprintLatch: sprint/stamina seal → sprint_hash. NOT UE Sprint / Unity stamina panels — agent sprint without stamina UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'stamina_key'],
        properties: {
          id: {
            type: 'string',
            description: 'Sprint context id (e.g. yard_run)',
          },
          gait: {
            type: 'string',
            enum: ['walk', 'jog', 'sprint', 'exhaust'],
            default: 'walk',
            description: 'Locomotion gait',
          },
          stamina_key: {
            type: 'string',
            description: 'Stamina resource key (e.g. stat.stamina)',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'mark_latch',
      description:
        'MarkLatch: mark/tag recipe → mark_hash. NOT UE Mark / Unity tag panels — id+target_key+style seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'target_key', 'style'],
        properties: {
          id: {
            type: 'string',
            description: 'Mark context id',
          },
          target_key: {
            type: 'string',
            description: 'Target entity/key to mark',
          },
          style: {
            type: 'string',
            enum: ['enemy', 'ally', 'loot', 'quest'],
            description: 'Mark style',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'heal_latch',
      description:
        'HealLatch: heal/revive seal → heal_hash. NOT UE Heal / Unity health panels — agent id+target_key+kind seal.',
      x_aether_tip:
        'One-shot heal — id + target_key + kind; verify heal_hash; keeps agent_ease.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'target_key', 'kind'],
        properties: {
          id: { type: 'string', description: 'Heal id (e.g. yard_med)' },
          target_key: {
            type: 'string',
            description: 'Target key (e.g. player.self)',
          },
          kind: {
            type: 'string',
            enum: ['potion', 'band', 'revive', 'aura'],
            description: 'Heal kind',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'lock_latch',
      description:
        'LockLatch: target-lock seal (id+target_key+strength → lock_hash). NOT UE Lock-On / Unity soft-lock panels.',
      x_aether_tip:
        'One-shot lock_hash seal — beats UE Lock-On / Unity soft-lock panels (agent_lock_latch beats_all).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'target_key', 'strength'],
        properties: {
          id: { type: 'string', description: 'Lock session id' },
          target_key: { type: 'string', description: 'Target entity key' },
          strength: {
            type: 'string',
            enum: ['soft', 'hard', 'assist', 'free'],
            description: 'Strength soft|hard|assist|free',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'aim_latch',
      description:
        'AimLatch: aim/ADS seal → aim_hash. NOT UE Aim / Unity ADS panels — agent aim without aim/ADS UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: {
            type: 'string',
            description: 'Aim context id (e.g. yard_rifle)',
          },
          zoom: {
            type: 'string',
            enum: ['hip', 'ads', 'scope', 'iron'],
            default: 'hip',
            description: 'Zoom mode',
          },
          stance: {
            type: 'string',
            enum: ['stand', 'crouch', 'prone'],
            default: 'stand',
            description: 'Body stance',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'dash_latch',
      description:
        'DashLatch: dash/dodge recipe → dash_hash. NOT UE Dash / Unity dodge panels — id+direction+i_frames_ms seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'direction', 'i_frames_ms'],
        properties: {
          id: {
            type: 'string',
            description: 'Dash context id',
          },
          direction: {
            type: 'string',
            enum: ['forward', 'back', 'left', 'right', 'up'],
            description: 'Dash direction',
          },
          i_frames_ms: {
            type: 'integer',
            minimum: 0,
            maximum: 1000,
            description: 'Invulnerability frames in ms (0..=1000)',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'trophy_latch',
      description:
        'TrophyLatch: achievement/trophy seal → trophy_hash. NOT UE Achievements / Unity trophy panels — agent id+trophy_key+rarity seal.',
      x_aether_tip:
        'One-shot trophy — id + trophy_key + rarity; verify trophy_hash; keeps agent_ease.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'trophy_key', 'rarity'],
        properties: {
          id: { type: 'string', description: 'Trophy id (e.g. first_orb)' },
          trophy_key: {
            type: 'string',
            description: 'Trophy key (e.g. trophy.orb)',
          },
          rarity: {
            type: 'string',
            enum: ['bronze', 'silver', 'gold', 'platinum'],
            description: 'Rarity tier',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'spectate_latch',
      description:
        'SpectateLatch: spectate seal (id+target_key+mode → spectate_hash). NOT UE Spectate / Unity spectator panels.',
      x_aether_tip:
        'One-shot spectate_hash seal — beats UE Spectate / Unity spectator panels (agent_spectate_latch beats_all).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'target_key', 'mode'],
        properties: {
          id: { type: 'string', description: 'Spectate session id' },
          target_key: { type: 'string', description: 'Target entity/player key' },
          mode: {
            type: 'string',
            enum: ['follow', 'free', 'director', 'killcam'],
            description: 'Mode follow|free|director|killcam',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'parry_latch',
      description:
        'ParryLatch: parry/block seal → parry_hash. NOT UE Parry / Unity block panels — agent defense without combat UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: {
            type: 'string',
            description: 'Parry event id (e.g. yard_guard)',
          },
          window_ms: {
            type: 'integer',
            minimum: 1,
            maximum: 2000,
            default: 120,
            description: 'Parry window ms 1..=2000',
          },
          result: {
            type: 'string',
            enum: ['parry', 'block', 'miss', 'punish'],
            default: 'parry',
            description: 'Outcome of the defense window',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'climb_latch',
      description:
        'ClimbLatch: climb/mantle recipe → climb_hash. NOT UE Climb / Unity mantle panels — id+surface_key+style seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'surface_key', 'style'],
        properties: {
          id: {
            type: 'string',
            description: 'Climb context id',
          },
          surface_key: {
            type: 'string',
            description: 'Climbable surface key',
          },
          style: {
            type: 'string',
            enum: ['ladder', 'ledge', 'free', 'mantle'],
            description: 'Climb style',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'codex_latch',
      description:
        'CodexLatch: lore/codex seal (id+entry_key+category → codex_hash). NOT UE Codex / Unity encyclopedia panels.',
      x_aether_tip:
        'One-shot codex_hash seal — beats UE Codex / Unity encyclopedia panels (agent_codex_latch beats_all).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'entry_key', 'category'],
        properties: {
          id: { type: 'string', description: 'Codex entry id' },
          entry_key: { type: 'string', description: 'Lore entry key' },
          category: {
            type: 'string',
            enum: ['lore', 'bestiary', 'item', 'character', 'place'],
            description: 'Category lore|bestiary|item|character|place',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'pet_latch',
      description:
        'PetLatch: companion/pet seal → pet_hash. NOT UE Pet / Unity companion panels — agent companions without pet UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'species_key'],
        properties: {
          id: {
            type: 'string',
            description: 'Pet id (e.g. neon_fox)',
          },
          species_key: {
            type: 'string',
            description: 'Species recipe key (e.g. pet.fox)',
          },
          bond: {
            type: 'string',
            enum: ['wild', 'tame', 'loyal', 'bonded'],
            default: 'tame',
            description: 'Bond level',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'bounty_latch',
      description:
        'BountyLatch: bounty/contract seal → bounty_hash. NOT UE Bounty / Unity contract panels — agent id+target_key+reward_key seal.',
      x_aether_tip:
        'One-shot bounty — id + target_key + reward_key; verify bounty_hash; keeps agent_ease.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'target_key', 'reward_key'],
        properties: {
          id: { type: 'string', description: 'Bounty id (e.g. orb_hunter)' },
          target_key: {
            type: 'string',
            description: 'Target key (e.g. npc.thief)',
          },
          reward_key: {
            type: 'string',
            description: 'Reward key (e.g. reward.gem)',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'stealth_latch',
      description:
        'StealthLatch: stealth recipe → stealth_hash. NOT UE Stealth / Unity detection panels — id+posture+noise seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'posture', 'noise'],
        properties: {
          id: {
            type: 'string',
            description: 'Stealth context id',
          },
          posture: {
            type: 'string',
            enum: ['stand', 'crouch', 'prone', 'hide'],
            description: 'Stealth posture',
          },
          noise: {
            type: 'string',
            enum: ['silent', 'soft', 'loud'],
            description: 'Noise profile',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'shop_latch',
      description:
        'ShopLatch: vendor/shop seal (id+stock_key+currency → shop_hash). NOT UE Shop / Unity IAP store panels.',
      x_aether_tip:
        'One-shot shop_hash seal — beats UE Shop / Unity IAP panels (agent_shop_latch beats_all).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'stock_key', 'currency'],
        properties: {
          id: { type: 'string', description: 'Shop/vendor id' },
          stock_key: { type: 'string', description: 'Stock catalog key' },
          currency: {
            type: 'string',
            enum: ['gold', 'gem', 'ticket', 'credit'],
            description: 'Currency gold|gem|ticket|credit',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'mount_latch',
      description:
        'MountLatch: ride/mount seal → mount_hash. NOT UE Mount / Unity ride panels — agent mounts without mount/ride UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'mount_key'],
        properties: {
          id: {
            type: 'string',
            description: 'Mount instance id (e.g. neon_bike)',
          },
          mount_key: {
            type: 'string',
            description: 'Mount recipe key (e.g. mount.hover)',
          },
          gait: {
            type: 'string',
            enum: ['walk', 'trot', 'gallop', 'fly', 'swim'],
            default: 'walk',
            description: 'Gait mode',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'camp_latch',
      description:
        'CampLatch: rest/camp site seal → camp_hash. NOT UE Camp / Unity rest panels — agent id+services+safe seal.',
      x_aether_tip:
        'One-shot camp — id + services CSV (e.g. save,craft) + safe bool; verify camp_hash; keeps agent_ease.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: { type: 'string', description: 'Camp / rest site id' },
          services: {
            type: 'string',
            description: 'Services CSV e.g. save,craft',
            default: '',
          },
          safe: {
            type: 'boolean',
            default: true,
            description: 'Whether the site is a safe rest zone',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'toast_latch',
      description:
        'ToastLatch: toast recipe → toast_hash. NOT UE Notification / Unity toast panels — id+severity+text_key seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'severity', 'text_key'],
        properties: {
          id: {
            type: 'string',
            description: 'Toast id',
          },
          severity: {
            type: 'string',
            enum: ['info', 'success', 'warn', 'error'],
            description: 'Toast severity',
          },
          text_key: {
            type: 'string',
            description: 'Locale/text key for toast body',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'rank_latch',
      description:
        'RankLatch: XP/rank seal (owner+level+xp → rank_hash). NOT UE Progression / Unity XP panels.',
      x_aether_tip:
        'One-shot rank_hash seal — beats UE Progression / Unity XP panels (agent_rank_latch beats_all).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['owner', 'level'],
        properties: {
          owner: { type: 'string', description: 'Owner id' },
          level: {
            type: 'integer',
            minimum: 1,
            maximum: 65535,
            description: 'Rank level >= 1',
          },
          xp: {
            type: 'integer',
            minimum: 0,
            default: 0,
            description: 'XP total',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'dock_latch',
      description:
        'DockLatch: vehicle dock/garage seal → dock_hash. NOT UE Hangar / Unity garage panels — agent docks without hangar/garage UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'vehicle', 'berth'],
        properties: {
          id: {
            type: 'string',
            description: 'Dock id (e.g. garage_1)',
          },
          vehicle: {
            type: 'string',
            description: 'Vehicle id (e.g. hover_bike)',
          },
          berth: {
            type: 'string',
            description: 'Berth/slot id (e.g. b2)',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'load_latch',
      description:
        'LoadLatch: loading screen seal → load_hash. NOT UE Loading Screen / Unity splash panels — agent id+tips+style seal.',
      x_aether_tip:
        'One-shot load screen — id + tips CSV + style bar|spinner|cinematic|minimal; verify load_hash; keeps agent_ease.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: { type: 'string', description: 'Load screen id (e.g. boot)' },
          tips: {
            type: 'string',
            description: 'Tips CSV e.g. tip_move,tip_ping',
            default: '',
          },
          style: {
            type: 'string',
            enum: ['bar', 'spinner', 'cinematic', 'minimal'],
            default: 'minimal',
            description: 'Load screen style',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'gate_latch',
      description:
        'GateLatch: progress gate recipe → gate_hash. NOT UE Gate / Unity checkpoint panels — id+requires+state seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'state'],
        properties: {
          id: {
            type: 'string',
            description: 'Gate id',
          },
          requires: {
            type: 'string',
            description: 'Comma-separated requirement tokens (optional)',
          },
          state: {
            type: 'string',
            enum: ['locked', 'open', 'passed', 'failed'],
            description: 'Gate state',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'wave_latch',
      description:
        'WaveLatch: encounter wave seal (id+spawns+index → wave_hash). NOT UE Wave Spawner / Unity wave panels.',
      x_aether_tip:
        'One-shot wave_hash seal — beats UE Wave Spawner / Unity wave panels (agent_wave_latch beats_all).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'spawns'],
        properties: {
          id: { type: 'string', description: 'Wave id' },
          spawns: {
            type: 'string',
            description: 'Comma-separated spawn recipe CSV (e.g. grunt:4,elite:1)',
          },
          index: {
            type: 'integer',
            minimum: 0,
            maximum: 65535,
            default: 0,
            description: 'Wave index 0..=65535',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'boost_latch',
      description:
        'BoostLatch: temporary buff/boost seal → boost_hash. NOT UE GameplayEffect / Unity buff panels — agent buffs without GameplayEffect UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'effect'],
        properties: {
          id: {
            type: 'string',
            description: 'Boost id (e.g. sprint)',
          },
          effect: {
            type: 'string',
            enum: ['speed', 'damage', 'shield', 'regen', 'stealth', 'jump'],
            description: 'Boost effect kind',
          },
          duration_s: {
            type: 'number',
            minimum: 0.1,
            maximum: 600,
            default: 10,
            description: 'Duration seconds 0.1..=600',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'combo_latch',
      description:
        'ComboLatch: combat combo seal → combo_hash. NOT UE Combo Graph / Unity combo panels — agent id+steps+window_ms seal.',
      x_aether_tip:
        'One-shot combo — id + steps CSV (e.g. l,l,h) + window_ms 50..5000; verify combo_hash; keeps agent_ease.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'steps'],
        properties: {
          id: { type: 'string', description: 'Combo id (e.g. light_3)' },
          steps: {
            type: 'string',
            description: 'Step CSV e.g. l,l,h',
          },
          window_ms: {
            type: 'integer',
            minimum: 50,
            maximum: 5000,
            default: 400,
            description: 'Input window ms between steps',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'radar_latch',
      description:
        'RadarLatch: proximity radar recipe → radar_hash. NOT UE/Unity radar widgets — id+radius+filters seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'radius'],
        properties: {
          id: {
            type: 'string',
            description: 'Radar id',
          },
          radius: {
            type: 'number',
            minimum: 1,
            maximum: 1000,
            description: 'Proximity radius (1..=1000)',
          },
          filters: {
            type: 'string',
            description: 'Comma-separated tag filters (optional)',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'trail_latch',
      description:
        'TrailLatch: trail/breadcrumb seal (id+points+fade → trail_hash). NOT UE Trail / Unity trail renderer panels.',
      x_aether_tip:
        'One-shot trail_hash seal — beats UE Trail / Unity trail renderer panels (agent_trail_latch beats_all).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'points'],
        properties: {
          id: { type: 'string', description: 'Trail id' },
          points: {
            type: 'string',
            description: 'Comma-separated point ids (CSV)',
          },
          fade: {
            type: 'number',
            minimum: 0,
            maximum: 60,
            default: 8,
            description: 'Fade time in seconds 0..=60',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'hint_latch',
      description:
        'HintLatch: tutorial/hint seal → hint_hash. NOT UE Tutorial / Unity Onboarding panels — agent hints without tutorial UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'text_key'],
        properties: {
          id: {
            type: 'string',
            description: 'Hint id (e.g. move_hint)',
          },
          text_key: {
            type: 'string',
            description: 'Localization / copy key (e.g. ui.move)',
          },
          trigger: {
            type: 'string',
            enum: ['enter', 'pickup', 'fail', 'idle', 'manual'],
            default: 'manual',
            description: 'When the hint fires',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'ping_latch',
      description:
        'PingLatch: world ping/marker seal → ping_hash. NOT UE Ping / Unity ping widgets — agent kind+target+from seal.',
      x_aether_tip:
        'One-shot ping — kind danger|loot|go|look|help|enemy + target + from; verify ping_hash; keeps agent_ease.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['kind', 'target', 'from'],
        properties: {
          kind: {
            type: 'string',
            enum: ['danger', 'loot', 'go', 'look', 'help', 'enemy'],
            description: 'Ping kind',
          },
          target: { type: 'string', description: 'Ping target id / place' },
          from: { type: 'string', description: 'Sender id (e.g. player)' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'party_latch',
      description:
        'PartyLatch: squad recipe → party_hash. NOT UE Party / Unity Lobby party — id+members+leader seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'members', 'leader'],
        properties: {
          id: {
            type: 'string',
            description: 'Party/squad id',
          },
          members: {
            type: 'string',
            description: 'Comma-separated member ids',
          },
          leader: {
            type: 'string',
            description: 'Leader member id',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'map_latch',
      description:
        'MapLatch: minimap/marker seal → map_hash. NOT UE MiniMap / Unity minimap widgets — agent markers without minimap UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: {
            type: 'string',
            description: 'Map view id (e.g. world)',
          },
          markers: {
            type: 'string',
            default: '',
            description: 'CSV marker ids',
          },
          zoom: {
            type: 'number',
            minimum: 0.1,
            maximum: 32,
            default: 1,
            description: 'Zoom 0.1..=32',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'emote_latch',
      description:
        'EmoteLatch: gesture/emote seal (id+clip+looping → emote_hash). NOT UE Emote / Unity AnimEvent panels.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'clip'],
        properties: {
          id: { type: 'string', description: 'Emote id' },
          clip: { type: 'string', description: 'Animation clip name' },
          looping: {
            type: 'boolean',
            default: false,
            description: 'Whether the emote loops',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'dialog_latch',
      description:
        'DialogLatch: branching dialogue seal → dialog_hash. NOT UE Dialogue / Unity Dialogue System panels — agent id+nodes+start seal.',
      x_aether_tip:
        'One-shot dialogue graph — id + nodes CSV + start node; verify dialog_hash; keeps agent_ease.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'nodes', 'start'],
        properties: {
          id: { type: 'string', description: 'Dialogue graph id' },
          nodes: {
            type: 'string',
            description: 'Node CSV e.g. greet,choice_a,choice_b,end',
          },
          start: { type: 'string', description: 'Start node id' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'crowd_latch',
      description:
        'CrowdLatch: crowd/NPC density seal → crowd_hash. NOT UE Mass Crowd / Unity crowd panels — agent crowds without Mass/crowd UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['zone'],
        properties: {
          zone: {
            type: 'string',
            description: 'Crowd zone id (e.g. plaza)',
          },
          count: {
            type: 'integer',
            minimum: 1,
            maximum: 10000,
            default: 200,
            description: 'Agent count 1..=10000',
          },
          habit: {
            type: 'string',
            enum: ['wander', 'gather', 'flee', 'cheer', 'work'],
            default: 'wander',
            description: 'Crowd habit',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'match_latch',
      description:
        'MatchLatch: match session recipe → match_hash. NOT UE Online Subsystem / Unity Lobby — mode+seats+region seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['mode', 'seats', 'region'],
        properties: {
          mode: {
            type: 'string',
            enum: ['solo', 'duo', 'squad', 'ffa', 'coop'],
            description: 'Match mode',
          },
          seats: {
            type: 'integer',
            minimum: 1,
            maximum: 64,
            description: 'Seat count (1..=64)',
          },
          region: {
            type: 'string',
            description: 'Match region token (e.g. us-east)',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'perk_latch',
      description:
        'PerkLatch: progression/perk seal (id+tree+rank → perk_hash). NOT UE Skill Tree / Unity talent panels.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'tree', 'rank'],
        properties: {
          id: { type: 'string', description: 'Perk id' },
          tree: { type: 'string', description: 'Perk tree name' },
          rank: {
            type: 'integer',
            minimum: 1,
            maximum: 10,
            description: 'Perk rank 1..=10',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'cover_latch',
      description:
        'CoverLatch: cover/combat stance seal → cover_hash. NOT UE Cover system / Unity cover panels — agent id+stance+facing seal.',
      x_aether_tip:
        'One-shot cover — id + stance full|half|crouch|blind|none + facing; verify cover_hash; keeps agent_ease.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'facing'],
        properties: {
          id: { type: 'string', description: 'Cover object / node id' },
          stance: {
            type: 'string',
            enum: ['full', 'half', 'crouch', 'blind', 'none'],
            default: 'half',
            description: 'Cover stance',
          },
          facing: {
            type: 'string',
            description: 'Facing token (e.g. north, +z)',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'weather_latch',
      description:
        'WeatherLatch: weather/atmosphere seal → weather_hash. NOT UE Sky Atmosphere / Unity Weather panels — agent weather without Sky/Weather UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['preset'],
        properties: {
          preset: {
            type: 'string',
            enum: ['clear', 'rain', 'fog', 'storm', 'snow', 'dust'],
            description: 'Weather preset',
          },
          intensity: {
            type: 'number',
            minimum: 0,
            maximum: 1,
            default: 0.5,
            description: 'Intensity 0..=1',
          },
          time_of_day: {
            type: 'string',
            enum: ['dawn', 'day', 'dusk', 'night'],
            default: 'day',
            description: 'Time of day',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'trade_latch',
      description:
        'TradeLatch: economy/trade seal (buyer+seller+sku+price → trade_hash). NOT UE Economy / Unity IAP panels.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['buyer', 'seller', 'sku'],
        properties: {
          buyer: { type: 'string' },
          seller: { type: 'string' },
          sku: { type: 'string' },
          price: {
            type: 'integer',
            minimum: 0,
            default: 0,
            description: 'Trade price (u32)',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'ai_latch',
      description:
        'AiLatch: NPC habit recipe → ai_hash. NOT UE Behavior Tree / Unity NavMeshAgent — agent id+habit+target seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'habit', 'target'],
        properties: {
          id: {
            type: 'string',
            description: 'NPC id',
          },
          habit: {
            type: 'string',
            enum: ['patrol', 'chase', 'flee', 'idle', 'guard', 'follow'],
            description: 'NPC habit',
          },
          target: {
            type: 'string',
            description: 'Habit target (route, tag, or id token)',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'loot_latch',
      description:
        'LootLatch: drop/loot table seal → loot_hash. NOT UE Loot tables / Unity loot drop panels — agent id+drops+seed seal.',
      x_aether_tip:
        'One-shot loot table — id + drops CSV (item:weight) + seed; verify loot_hash; keeps agent_ease.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'drops'],
        properties: {
          id: { type: 'string', description: 'Loot table id (e.g. chest_a)' },
          drops: {
            type: 'string',
            description: 'Drops CSV e.g. orb:0.5,key:0.1',
          },
          seed: {
            type: 'integer',
            minimum: 0,
            default: 0,
            description: 'Deterministic roll seed',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'zone_latch',
      description:
        'ZoneLatch: streaming zone seal → zone_hash. NOT World Partition / Addressables panels — agent zone graph without streaming UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: {
            type: 'string',
            description: 'Zone id (e.g. yard_a)',
          },
          neighbors: {
            type: 'string',
            default: '',
            description: 'CSV neighbor zone ids',
          },
          lod: {
            type: 'integer',
            minimum: 0,
            maximum: 4,
            default: 0,
            description: 'LOD tier 0..=4',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'cut_latch',
      description:
        'CutLatch: cutscene seal (id+beats+cam_hash → cut_hash). NOT Sequencer / Timeline director panels — AAA easy cutscene.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'beats'],
        properties: {
          id: { type: 'string', description: 'Cutscene id' },
          beats: {
            type: 'string',
            description: 'Comma-separated beat ids (CSV)',
          },
          cam_hash: {
            type: 'string',
            description: 'Optional camera latch hash',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'cam_latch',
      description:
        'CamLatch: cinematic camera recipe → cam_hash. NOT Sequencer / Cinemachine — agent id+mode+look_at seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'mode', 'look_at'],
        properties: {
          id: {
            type: 'string',
            description: 'Camera shot id',
          },
          mode: {
            type: 'string',
            enum: ['orbit', 'follow', 'fixed', 'dolly', 'shake'],
            description: 'Camera mode',
          },
          look_at: {
            type: 'string',
            description: 'Look-at target tag or id token',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'input_latch',
      description:
        'InputLatch: action map bind → input_hash. NOT Unity Input System / UE Enhanced Input panels — agent map_id+actions+device seal.',
      x_aether_tip:
        'One-shot input map — map_id + actions CSV + device keyboard|gamepad|touch|mixed|any; verify input_hash; keeps agent_ease.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['map_id', 'actions'],
        properties: {
          map_id: { type: 'string', description: 'Action map id (e.g. player)' },
          actions: {
            type: 'string',
            description: 'Comma-separated action names (e.g. move,jump,fire)',
          },
          device: {
            type: 'string',
            enum: ['keyboard', 'gamepad', 'touch', 'mixed', 'any'],
            default: 'any',
            description: 'Device class for the map',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'quest_latch',
      description:
        'QuestLatch: objective/quest seal → quest_hash. NOT UE Quest Framework / Unity Quest System panels — agent objectives without quest UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'objectives'],
        properties: {
          id: {
            type: 'string',
            description: 'Quest id (e.g. neon_intro)',
          },
          objectives: {
            type: 'string',
            description: 'CSV objective ids (e.g. reach_yard,collect_orb)',
          },
          state: {
            type: 'string',
            enum: ['locked', 'active', 'complete', 'failed'],
            default: 'active',
            description: 'Quest state',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'market_latch',
      description:
        'MarketLatch: marketplace pack import seal (source+sku+version → market_hash). NOT Asset Store/Fab panels — keeps pack_latch.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['sku'],
        properties: {
          source: {
            type: 'string',
            enum: ['unity', 'unreal', 'godot', 'bevy', 'synty', 'generic'],
            default: 'generic',
            description: 'Marketplace source',
          },
          sku: { type: 'string', description: 'Pack SKU / product id' },
          version: {
            type: 'string',
            default: '1.0.0',
            description: 'Pack version',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'ecs_pack',
      description:
        'EcsPack: ECS composition pack seal → ecs_pack_hash. NOT DOTS/Mass panels — agent id+components recipe.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'components'],
        properties: {
          id: {
            type: 'string',
            description: 'Pack id (e.g. combatant)',
          },
          components: {
            type: 'array',
            minItems: 1,
            maxItems: 128,
            items: { type: 'string', minLength: 1 },
            description: 'Component names in the pack (1..128)',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'hud_bind',
      description:
        'HudBind: widget→path HUD data-bind digest → hud_bind_hash. NOT UMG ViewModels / UI Toolkit binding panels.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'bindings'],
        properties: {
          id: { type: 'string', description: 'HUD bind set id' },
          bindings: {
            type: 'array',
            minItems: 1,
            maxItems: 64,
            items: {
              type: 'object',
              additionalProperties: false,
              required: ['widget', 'path'],
              properties: {
                widget: { type: 'string' },
                path: { type: 'string', description: 'Data source path' },
              },
            },
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'mat_latch',
      description:
        'MatLatch: PBR material recipe → mat_hash. NOT Shader Graph / Material Editor — agent id+base_color+roughness+metallic seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'base_color'],
        properties: {
          id: {
            type: 'string',
            description: 'Material id',
          },
          base_color: {
            type: 'string',
            description: 'Base color (e.g. #33ffcc)',
          },
          roughness: {
            type: 'number',
            minimum: 0,
            maximum: 1,
            default: 0.5,
            description: 'Roughness 0..1',
          },
          metallic: {
            type: 'number',
            minimum: 0,
            maximum: 1,
            default: 0,
            description: 'Metallic 0..1',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'line_latch',
      description:
        'LineLatch: bind dialogue/VO line (id+speaker+text) → line_hash. NOT MetaHuman/Wave panels — agent dialogue seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'speaker', 'text'],
        properties: {
          id: { type: 'string', description: 'Line id' },
          speaker: { type: 'string', description: 'Speaker tag' },
          text: {
            type: 'string',
            maxLength: 4096,
            description: 'Dialogue / VO text',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'job_latch',
      description:
        'JobLatch: deferred job/schedule seal → job_hash. NOT Unity Job System / UE TaskGraph — agent id+deps+priority recipe.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: {
            type: 'string',
            description: 'Job id',
          },
          deps: {
            type: 'array',
            maxItems: 64,
            items: { type: 'string' },
            description: 'Dependency job ids (≤64)',
          },
          priority: {
            type: 'integer',
            minimum: 0,
            maximum: 15,
            default: 0,
            description: 'Priority 0..15',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'xr_latch',
      description:
        'XrLatch: bind XR session recipe (form_factor+tracking) → xr_hash. NOT OpenXR/XR Toolkit panels — agent XR seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          form_factor: {
            type: 'string',
            enum: ['headset', 'handheld', 'desktop_preview'],
            default: 'headset',
            description: 'XR form factor',
          },
          tracking: {
            type: 'string',
            enum: ['3dof', '6dof', 'passthrough'],
            default: '6dof',
            description: 'Tracking mode',
          },
          version: {
            type: 'string',
            default: '0.1.0',
            description: 'Session recipe version',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'mobile_host',
      description:
        'MobileHost: mobile host package seal → mobile_host_hash. NOT Unity mobile player / UE mobile packaging UI — agent os+abi+version recipe.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['os', 'abi', 'version'],
        properties: {
          os: {
            type: 'string',
            enum: ['android', 'ios'],
            description: 'Target mobile OS',
          },
          abi: {
            type: 'string',
            enum: ['arm64', 'x86_64', 'universal'],
            description: 'CPU ABI / slice',
          },
          version: {
            type: 'string',
            minLength: 1,
            description: 'Host package version string',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'ship_artifact',
      description:
        'ShipArtifact: real publish artifact digest (cook_hash+version → artifact_hash). NOT Hub/UBT package UI — AAA-assist ship gap beyond stub.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['cook_hash'],
        properties: {
          target: {
            type: 'string',
            enum: ['web', 'linux', 'macos', 'windows'],
            default: 'web',
            description: 'Publish target',
          },
          cook_hash: {
            type: 'string',
            description: 'Cook digest from cook_seal / cook path',
          },
          version: {
            type: 'string',
            default: '0.1.0',
            description: 'Artifact version string',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'content_weave',
      description:
        'ContentWeave: one-shot art/audio/VFX/UI bind batch → weave_hash. NOT per-panel GenOps — AAA easy content channels in one call.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['title', 'channels'],
        properties: {
          title: {
            type: 'string',
            description: 'Content title / slice name',
          },
          channels: {
            type: 'array',
            minItems: 1,
            maxItems: 16,
            items: {
              type: 'string',
              enum: ['art', 'audio', 'vfx', 'ui', 'sfx', 'music', 'hud'],
            },
            description: 'Content channels to weave (1..16, deduped)',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'assist_apply',
      description:
        'AssistApply: execute AssistLatch stage chain → apply_hash. NOT Hub wizards / Gauntlet — AAA one-shot apply (plan>gen_ops>prefab>cook>playtest>ship).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['assist_hash', 'stage_digests'],
        properties: {
          assist_hash: {
            type: 'string',
            description: 'Sealed assist_hash from assist_latch',
          },
          stage_digests: {
            type: 'array',
            minItems: 6,
            maxItems: 6,
            items: { type: 'string', minLength: 1 },
            description:
              'Exactly 6 digests: plan > gen_ops > prefab > cook > playtest > ship',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'studio_latch',
      description:
        'StudioLatch: AAA content director → studio_hash. NOT Editor/DCC production boards — pillar digest agents execute.',
      x_aether_tip:
        'One-shot studio pass — title + pillars (art/audio/vfx/ui/net/levels…) + budget_tokens; verify studio_hash; keeps game_build.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['title', 'pillars'],
        properties: {
          title: { type: 'string', description: 'Studio pass / project title' },
          pillars: {
            type: 'array',
            minItems: 1,
            maxItems: 16,
            items: { type: 'string' },
            description: 'Content pillars e.g. art, audio, vfx, ui, net, levels',
          },
          budget_tokens: {
            type: 'integer',
            minimum: 1,
            maximum: 1000000,
            default: 50000,
            description: 'Agent budget tokens for the pass',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'genre_pack',
      description:
        'GenrePack: AAA genre recipe kit → genre_hash. NOT Hub project templates — agent kit+hash so AAA slices are easy.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['genre'],
        properties: {
          genre: {
            type: 'string',
            enum: ['action', 'fps', 'platformer', 'puzzle', 'racing', 'rpg'],
            description: 'Genre kit id',
          },
          kit_version: {
            type: 'string',
            default: '1',
            description: 'Kit version string',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'assist_latch',
      description:
        'AssistLatch: one-shot AAA vertical-slice assist → assist_hash (plan→gen_ops→prefab→cook→playtest→ship). NOT Hub/wizard checklists — agent chain digest, not DCC chrome.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['genre', 'title'],
        properties: {
          genre: { type: 'string', description: 'Game genre (e.g. action, puzzle)' },
          title: { type: 'string', description: 'Slice title' },
          scope: {
            type: 'string',
            enum: ['vertical_slice', 'prototype', 'ship_stub'],
            default: 'vertical_slice',
            description: 'Assist scope',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'fracture_latch',
      description:
        'FractureLatch: fracture/destruct recipe → fracture_hash. NOT Chaos Destruction — agent recipe+hash seal, not destruction panels.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'pieces'],
        properties: {
          id: {
            type: 'string',
            description: 'Target id to fracture',
          },
          pieces: {
            type: 'integer',
            minimum: 2,
            maximum: 256,
            description: 'Piece count 2..256',
          },
          seed: {
            type: 'integer',
            minimum: 0,
            default: 0,
            description: 'Deterministic fracture seed',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'host_pack',
      description:
        'HostPack: seal native desktop host package recipe → host_pack_hash. NOT UE packaged build / Unity Hub — agent host seal, keeps cold_start.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          target: {
            type: 'string',
            enum: ['linux', 'macos', 'windows', 'wasm'],
            default: 'linux',
            description: 'Host OS target',
          },
          features: {
            type: 'array',
            items: { type: 'string' },
            maxItems: 64,
            description: 'Optional feature flags (sorted into digest)',
          },
          version: {
            type: 'string',
            default: '0.1.0',
            description: 'Package version string',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'listener_latch',
      description:
        'ListenerLatch: bind 3D listener pose + max_distance → listener_hash. Not Unity AudioSource attenuation panels.',
      x_aether_tip:
        'One-shot spatial listener seal for agent verify — not AudioSource rolloff UI. Keeps agent_rtt path.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'max_distance'],
        properties: {
          id: { type: 'string', description: 'Listener id' },
          x: { type: 'number', default: 0 },
          y: { type: 'number', default: 0 },
          z: { type: 'number', default: 0 },
          max_distance: {
            type: 'number',
            exclusiveMinimum: 0,
            maximum: 10000,
            description: 'Attenuation max distance',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'locale_latch',
      description:
        'LocaleLatch: string table bind → locale_hash. NOT TextMeshPro / localization panels — agent recipe+hash seal, not TMP UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['locale', 'entries'],
        properties: {
          locale: {
            type: 'string',
            description: 'Locale id (e.g. en, ja)',
          },
          entries: {
            description:
              'String table: object map { key: value } or array of { key, value } (1..512)',
            oneOf: [
              {
                type: 'object',
                additionalProperties: { type: 'string' },
              },
              {
                type: 'array',
                minItems: 1,
                maxItems: 512,
                items: {
                  type: 'object',
                  additionalProperties: false,
                  required: ['key', 'value'],
                  properties: {
                    key: { type: 'string' },
                    value: { type: 'string' },
                  },
                },
              },
            ],
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'pose_latch_plus',
      description:
        'PoseLatch++: bind extended joints beyond humanoid-8 → pose_plus_hash. NOT Mecanim/AnimBP — keeps agent_pose_seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'joints'],
        properties: {
          id: { type: 'string', minLength: 1, description: 'Skeleton / character id' },
          joints: {
            type: 'array',
            minItems: 1,
            maxItems: 128,
            items: { type: 'string', minLength: 1 },
            description: 'Extra joint names beyond humanoid-8',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'query_latch',
      description:
        'QueryLatch: seal spatial overlap/sweep/ray recipe → query_hash (NOT Unity Overlap / UE Sweep panels). Keeps verify_loop / query rtt.',
      x_aether_tip:
        'One-shot spatial query seal — kind overlap|sweep|ray; verify query_hash; not Overlap/Sweep panels.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          kind: {
            type: 'string',
            enum: ['overlap', 'sweep', 'ray'],
            default: 'overlap',
          },
          x: { type: 'number', default: 0 },
          y: { type: 'number', default: 0 },
          z: { type: 'number', default: 0 },
          radius: { type: 'number', exclusiveMinimum: 0, maximum: 10000, default: 1 },
          layer: { type: 'integer', minimum: 0, default: 1 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'foliage_latch',
      description:
        'FoliageLatch: foliage scatter bind → foliage_hash. NOT UE Foliage / Terrain paint — agent recipe+hash seal, not paint tools.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'species'],
        properties: {
          id: {
            type: 'string',
            description: 'Scatter patch id (e.g. grove)',
          },
          species: {
            type: 'string',
            description: 'Species key (e.g. pine)',
          },
          count: {
            type: 'integer',
            minimum: 1,
            maximum: 50000,
            default: 128,
            description: 'Instance count 1..50000',
          },
          seed: {
            type: 'integer',
            minimum: 0,
            default: 0,
            description: 'Scatter seed',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'morph_latch',
      description:
        'MorphLatch: morph/blendshape weight seal → morph_hash. NOT Mecanim BlendShapes — agent weight channels + hash, not Unity BlendShapes panels.',
      x_aether_tip:
        'One-shot morph weights — id + name→0..1 map (1..64); verify morph_hash; keeps pose_seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'weights'],
        properties: {
          id: { type: 'string', description: 'Morph target set id' },
          weights: {
            description:
              'Morph name → weight 0..1 (object map), or array of {name, weight}',
            oneOf: [
              {
                type: 'object',
                additionalProperties: {
                  type: 'number',
                  minimum: 0,
                  maximum: 1,
                },
              },
              {
                type: 'array',
                minItems: 1,
                maxItems: 64,
                items: {
                  type: 'object',
                  additionalProperties: false,
                  required: ['name', 'weight'],
                  properties: {
                    name: { type: 'string' },
                    weight: { type: 'number', minimum: 0, maximum: 1 },
                    w: { type: 'number', minimum: 0, maximum: 1 },
                  },
                },
              },
            ],
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'cook_seal',
      description:
        'CookSeal: seal an asset cook/addressable pack digest (pack_id + entries) → cook_hash. Not Addressables/IoStore panels.',
      x_aether_tip:
        'One-shot cook digest for agent verify — not Unity Addressables or Unreal IoStore UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['pack_id', 'entries'],
        properties: {
          pack_id: { type: 'string', description: 'Cook pack id' },
          entries: {
            type: 'integer',
            minimum: 1,
            maximum: 100000,
            description: 'Entry count in the cooked pack',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'ship_latch',
      description:
        'ShipLatch: publish/cook digest → ship_hash. NOT Hub/UBT export panels — agent cook seal, not packaging UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          target: {
            type: 'string',
            enum: ['web', 'native', 'wasm'],
            default: 'web',
            description: 'Ship target',
          },
          profile: {
            type: 'string',
            enum: ['debug', 'release', 'dist'],
            default: 'dist',
            description: 'Cook profile',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'vfx_latch',
      description:
        'VfxLatch: particle/VFX recipe → vfx_hash. NOT Niagara / VFX Graph — agent recipe+hash seal, not visual effect graph panels.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['cue'],
        properties: {
          cue: {
            type: 'string',
            description: 'VFX cue id (e.g. spark_burst)',
          },
          count: {
            type: 'integer',
            minimum: 1,
            maximum: 50000,
            default: 128,
            description: 'Particle count 1..50000',
          },
          lifetime_ms: {
            type: 'integer',
            minimum: 1,
            maximum: 60000,
            default: 900,
            description: 'Lifetime ms 1..60000',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'soft_intent',
      description:
        'SoftIntent: bind an agent soft-body/cloth recipe (id, particles, stiffness) and seal soft_hash (not Chaos cloth / SoftBody panels).',
      x_aether_tip:
        'One-shot soft/cloth authoring — does not touch soa_step claims; not Unreal Chaos cloth or Unity SoftBody.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          id: { type: 'string', default: 'cape' },
          particles: { type: 'integer', minimum: 4, maximum: 4096, default: 64 },
          stiffness: { type: 'number', minimum: 0, maximum: 1, default: 0.4 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'drive_latch',
      description:
        'DriveLatch: bind agent drive contract (mode/max_speed/turn_rate) → drive_hash (NOT CharacterController/CMC panels).',
      x_aether_tip:
        'One-shot drive contract — mode walk|run|fly|swim|vehicle; verify drive_hash; not CMC.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: { type: 'string', description: 'Drive contract id' },
          mode: {
            type: 'string',
            enum: ['walk', 'run', 'fly', 'swim', 'vehicle'],
            default: 'walk',
          },
          max_speed: { type: 'number', minimum: 0.01, maximum: 200, default: 5 },
          turn_rate: { type: 'number', default: 1.5 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'wheel_latch',
      description:
        'WheelLatch: bind vehicle wheel contract (count/drive/steer) → wheel_hash. NOT WheelCollider / Chaos Vehicle — agent wheel seal, not vehicle physics panels.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['vehicle_id'],
        properties: {
          vehicle_id: {
            type: 'string',
            description: 'Vehicle id for the wheel contract',
          },
          wheel_count: {
            type: 'integer',
            minimum: 2,
            maximum: 8,
            default: 4,
            description: 'Wheel count 2..8',
          },
          drive: {
            type: 'string',
            enum: ['fwd', 'rwd', 'awd'],
            default: 'awd',
            description: 'Drive layout fwd|rwd|awd',
          },
          max_steer: {
            type: 'number',
            minimum: 0,
            maximum: 1.5,
            default: 0.6,
            description: 'Max steer radians-ish 0..1.5',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'shader_intent',
      description:
        'ShaderIntent: text→validated sandboxed WGSL + hash. Refuses unsafe/unbounded loops. Not Shader Graph / Material Editor.',
      x_aether_tip: 'Pass a short material intent string; never request while-true / loop { / atomics.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['intent'],
        properties: {
          intent: { type: 'string', description: 'Natural-language shader intent (sandboxed WGSL stub)' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'ik_intent',
      description:
        'IkIntent: bind an IK effector (id, bone, xyz target) and seal ik_hash (not Control Rig / SkeletonIK panels).',
      x_aether_tip:
        'One-shot IK goal+seal — extends pose_seal; not Unreal Control Rig or Unity Animation Rigging panels.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          id: { type: 'string', default: 'hero' },
          bone: { type: 'string', default: 'hand_r' },
          x: { type: 'number', default: 0.5 },
          y: { type: 'number', default: 1.2 },
          z: { type: 'number', default: -0.1 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'ability_seal',
      description:
        'AbilitySeal: grant an actor ability (ability_id + cooldown_ms) → ability_hash. Not GameplayAbilities panels.',
      x_aether_tip:
        'One-shot GAS-class ability grant+hash for closed-loop verify — not UE GameplayAbility graphs.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['actor_id', 'ability_id'],
        properties: {
          actor_id: { type: 'string', minLength: 1 },
          ability_id: { type: 'string', minLength: 1 },
          cooldown_ms: {
            type: 'integer',
            minimum: 0,
            maximum: 600000,
            default: 0,
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'beat_track',
      description:
        'BeatTrack: seal an agent beat track (track_id + bpm + beats) → beat_hash. Not Timeline/Sequencer panels.',
      x_aether_tip:
        'One-shot bpm+beats seal for closed-loop verify — not Unity Timeline / Unreal Sequencer UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['track_id'],
        properties: {
          track_id: { type: 'string', minLength: 1 },
          bpm: { type: 'number', minimum: 30, maximum: 300, default: 120 },
          beats: { type: 'integer', minimum: 1, maximum: 10000, default: 16 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'post_latch',
      description:
        'PostLatch: compose bloom+vignette+exposure recipe → post_hash. NOT URP/UE PP volumes — agent post seal, not post-process volume panels.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          bloom: {
            type: 'number',
            minimum: 0,
            maximum: 1,
            default: 0.3,
            description: 'Bloom amount 0..1',
          },
          vignette: {
            type: 'number',
            minimum: 0,
            maximum: 1,
            default: 0.2,
            description: 'Vignette amount 0..1',
          },
          exposure: {
            type: 'number',
            minimum: 0,
            maximum: 1,
            default: 0.55,
            description: 'Exposure amount 0..1',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'prefab_seal',
      description:
        'PrefabSeal: bind prefab instance id+pos → prefab_hash. NOT Unity Prefab panels — extends pack_seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['prefab_id', 'instance_id'],
        properties: {
          prefab_id: { type: 'string' },
          instance_id: { type: 'string' },
          x: { type: 'number', default: 0 },
          y: { type: 'number', default: 0 },
          z: { type: 'number', default: 0 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'volume_intent',
      description:
        'VolumeIntent: stamp an agent volume/fog field (density, height_m, rgb) and seal volume_hash (not Niagara fog panels).',
      x_aether_tip:
        'One-shot volume/fog authoring — does not touch density_fps claims; not Unreal Niagara ExponentialHeightFog.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          density: { type: 'number', minimum: 0, maximum: 1, default: 0.35 },
          height_m: { type: 'number', exclusiveMinimum: 0, maximum: 1000, default: 40 },
          r: { type: 'number', minimum: 0, maximum: 1, default: 0.6 },
          g: { type: 'number', minimum: 0, maximum: 1, default: 0.7 },
          b: { type: 'number', minimum: 0, maximum: 1, default: 0.8 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'host_seal',
      description:
        'HostSeal: seal a headless ToolRuntime host profile (tick_hz + max_entities) → host_hash. Not UE dedicated-server panels.',
      x_aether_tip:
        'One-shot headless host digest for soak/cold_start — not dedicated-server UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          tick_hz: { type: 'integer', minimum: 1, maximum: 240, default: 60 },
          max_entities: {
            type: 'integer',
            minimum: 1,
            maximum: 1000000,
            default: 10000,
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'compose',
      description:
        'Natural-language world authoring. Spawns prefabs and/or changes mood from a prompt (offline intent parser). TIP: prefer load_scene / boot_playable when a packaged scene fits.',
      x_aether_tip: 'Prefer load_scene or boot_playable over N× compose/spawn for common goals.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['prompt'],
        properties: {
          prompt: {
            type: 'string',
            minLength: 1,
            maxLength: 240,
            description: 'e.g. "12 golden monoliths", "neon rain city", "clear", "storm"',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'spawn',
      description: 'Spawn a typed prefab at a world position.',
      x_aether_tip: 'Prefer burst_spawn for crowds; tag entities you will query later.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['kind'],
        properties: {
          kind: {
            type: 'string',
            enum: ['monolith', 'crystal', 'orb', 'tower', 'knot', 'spire', 'arch', 'drone'],
          },
          x: { type: 'number', default: 0 },
          y: { type: 'number', default: 0 },
          z: { type: 'number', default: 0 },
          scale: { type: 'number', minimum: 0.1, maximum: 8, default: 1 },
          yaw: { type: 'number', description: 'Radians', default: 0 },
          tag: { type: 'string', description: 'Extra tag to attach' },
          spin: { type: 'boolean', default: true },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'despawn',
      description: 'Remove an entity by id, or all matching a tag.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          id: { type: 'integer' },
          tag: { type: 'string' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'set_transform',
      description: 'Set position / yaw / scale on an entity.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: { type: 'integer' },
          x: { type: 'number' },
          y: { type: 'number' },
          z: { type: 'number' },
          yaw: { type: 'number' },
          scale: { type: 'number', minimum: 0.1, maximum: 8 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'set_mood',
      description: 'Switch lighting / fog / bloom mood.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['mood'],
        properties: {
          mood: { type: 'string', enum: ['dusk', 'neon', 'storm', 'ember', 'crystal'] },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'set_camera',
      description: 'Teleport / aim the fly camera.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          x: { type: 'number' },
          y: { type: 'number' },
          z: { type: 'number' },
          yaw: { type: 'number' },
          pitch: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'clear',
      description: 'Clear props. Default: AI-authored only. Pass all=true to clear every prop.',
      x_aether_tip: 'Wipes world — follow with boot_playable or load_scene; stale ids invalidate.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          all: { type: 'boolean', default: false },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'ping',
      description: 'Health check. Returns engine identity and capability flags.',
      x_aether_tip: 'Health/RTT probe; prefer after aether:ready.',
      parameters: { type: 'object', additionalProperties: false, properties: {} },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'burst_spawn',
      description:
        'GPU-instanced crowd spawn (1 draw call). Use for thousands of units — faster agent bulk authoring than per-entity spawn.',
      x_aether_tip: 'Lean InstanceSoa fill for density/scorecard — not GPU InstancedField.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          count: { type: 'integer', minimum: 1, maximum: 20000, default: 2000 },
          radius: { type: 'number', minimum: 2, maximum: 80, default: 18 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'set_quality',
      description: 'Lock or auto-tune render quality tier for frame budget.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['tier'],
        properties: {
          tier: { type: 'string', enum: ['ultra', 'high', 'balanced', 'fast', 'auto'] },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'benchmark',
      description:
        'Microbench agent-critical paths: observe latency, tool round-trip, instanced fill. Returns ms + throughput targets.',
      x_aether_tip: 'Fills lastBench for scorecard; prefer digest observe path.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          instances: { type: 'integer', minimum: 100, maximum: 20000, default: 5000 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'save_world',
      description: 'Serialize world (entities, mood, camera, instances) to memory + localStorage.',
      parameters: { type: 'object', additionalProperties: false, properties: {} },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'load_world',
      description: 'Restore last save_world / localStorage snapshot.',
      parameters: { type: 'object', additionalProperties: false, properties: {} },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'enable_physics',
      description: 'Attach a dynamic sphere body to an entity (gravity + collisions).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: { type: 'integer' },
          radius: { type: 'number', minimum: 0.1, maximum: 5, default: 0.55 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'impulse',
      description: 'Apply linear impulse to a physics body (auto-enables physics if needed).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: { type: 'integer' },
          x: { type: 'number', default: 0 },
          y: { type: 'number', default: 0 },
          z: { type: 'number', default: 0 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'joint_latch',
      description:
        'JointLatch: create ball/hinge/fixed/distance joint (or recipe ragdoll_chain). Not PhysX/Chaos/Joint3D.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          a: { type: 'integer' },
          b: { type: 'integer' },
          kind: { type: 'string', enum: ['ball', 'hinge', 'fixed', 'distance'], default: 'distance' },
          rest: { type: 'number' },
          limit_min: { type: 'number' },
          limit_max: { type: 'number' },
          recipe: { type: 'string', enum: ['ragdoll_chain'] },
          bodies: { type: 'array', items: { type: 'integer' } },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'joint_break',
      description: 'Break a JointLatch joint by id.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: { id: { type: 'integer' } },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'joint_limit',
      description: 'Update JointLatch limit_min/limit_max.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: { type: 'integer' },
          limit_min: { type: 'number', default: 0 },
          limit_max: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'joint_seal',
      description:
        'Seal JointLatch joints → joint_hash + world_hash. Optional joints[] batch first.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          joints: {
            type: 'array',
            items: { type: 'object', additionalProperties: true },
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'graph_latch',
      description:
        'GraphLatch: seal clip graph → graph_hash + world_hash (deepens PoseSeal vs AnimBP MCP).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: { id: { type: 'integer' } },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'sound',
      description: 'Play a procedural cue.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['name'],
        properties: {
          name: { type: 'string', enum: ['blip', 'thump', 'chime'] },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'list_catalog',
      description:
        'List scenes, prefabs, materials, clips, moods, tools, ecs summary. Honest scope (not AAAA-complete).',
      x_aether_tip: 'First discovery call: moods/materials/scenes/ecs + wins_at honesty.',
      parameters: { type: 'object', additionalProperties: false, properties: {} },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'ecs_catalog',
      description:
        'Agent SoA component schemas + skill recipes + plugin packs. Prefer compact=true; then ecs_compose.',
      x_aether_tip: 'SoA schemas + skill recipes; feed steps to run_plan or ecs_compose.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          section: {
            type: 'string',
            enum: ['all', 'components', 'skills', 'packs', 'c', 's', 'p'],
            default: 'all',
            description: 'components | skills | packs | all (c/s/p aliases)',
          },
          id: {
            type: 'string',
            description: 'Optional component, skill, or pack id (e.g. rigidbody, knockable, stage_kit)',
          },
          compact: {
            type: 'boolean',
            default: true,
            description: 'Short keys (f/t/b/k) to save tokens',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'ecs_compose',
      description:
        'Apply an ECS skill or plugin pack with $last binding. Agent-first compose — faster than Bevy plugin hunting.',
      x_aether_tip: 'One-call skill/pack apply with $last binding — beats Bevy plugin hunt.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          skill: {
            type: 'string',
            description: 'Skill id from ecs_catalog (e.g. knockable, verify_mutate)',
          },
          pack: {
            type: 'string',
            description: 'Pack id from ecs_catalog (e.g. physics_toys, stage_kit); expands skills in order',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'list_scenes',
      description: 'List builtin + /scenes/*.json hot-loadable scene names.',
      x_aether_tip: 'Then load_scene; packaged JSON beats N× spawn.',
      parameters: { type: 'object', additionalProperties: false, properties: {} },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'load_scene',
      description:
        'Load a scene by name (builtin demos or /scenes/<name>.json). Prefer list_scenes first.',
      x_aether_tip: 'Cheapest playable world; or boot_playable for character mode too.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['name'],
        properties: {
          name: {
            type: 'string',
            description: 'e.g. atrium, neon_yard, arena, vault',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'set_material',
      description: 'Assign a named material to an entity.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'material'],
        properties: {
          id: { type: 'integer' },
          material: {
            type: 'string',
            enum: ['metal_dark', 'gold_emit', 'teal_glass', 'ember', 'ice', 'ceramic'],
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'play_anim',
      description: 'Play a named clip on an entity (idle_bob | spin | pulse | orbit_yaw).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'clip'],
        properties: {
          id: { type: 'integer' },
          clip: { type: 'string', enum: ['idle_bob', 'spin', 'pulse', 'orbit_yaw'] },
          speed: { type: 'number', minimum: 0.1, maximum: 5, default: 1 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'plan',
      description:
        'Compile a natural-language goal into an ordered, efficient tool batch (does not execute). Prefer before mutating. TIP: for playable one-shot use boot_playable instead.',
      x_aether_tip: 'Inspect steps before run_plan; boot_playable collapses playable goals to 1 call.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['goal'],
        properties: { goal: { type: 'string', minLength: 1, maxLength: 240 } },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'run_plan',
      description:
        'plan(goal) then execute steps sequentially. Best default for multi-step autonomy. TIP: boot_playable is fewer steps for playable scenes; repair_from_error recovers failures.',
      x_aether_tip: 'Default autonomy path; prefer boot_playable when goal is just get a playable scene.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['goal'],
        properties: { goal: { type: 'string', minLength: 1, maxLength: 240 } },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'inspect_entity',
      description: 'Deep-inspect one entity: transform, tags, components, nearby ids via spatial hash.',
      x_aether_tip: 'Deep one-entity read when observe digest is not enough.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: { type: 'integer' },
          radius: { type: 'number', minimum: 0.5, maximum: 40, default: 6 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'query',
      description: 'Filter entities by tag/prefab/components/proximity. Use before targeted impulses.',
      x_aether_tip: 'Tag/spatial lookup before mutate; prefer over guessing ids.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          tag: { type: 'string' },
          prefab: { type: 'string' },
          has: { type: 'array', items: { type: 'string' } },
          near: {
            type: 'object',
            properties: {
              x: { type: 'number' },
              y: { type: 'number' },
              z: { type: 'number' },
              radius: { type: 'number' },
            },
          },
          limit: { type: 'integer', minimum: 1, maximum: 200, default: 32 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'scorecard',
      description:
        'Compare agent workflow baselines and inspect local rendering evidence pending a common workload.',
      x_aether_tip: 'Use completion.pending for rendering comparisons that need a shared workload.',
      parameters: { type: 'object', additionalProperties: false, properties: {} },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'set_control_mode',
      description: 'Switch camera rig: fly (noclip) or character (grounded FPS).',
      x_aether_tip: 'character for playable; fly for free cam.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['mode'],
        properties: { mode: { type: 'string', enum: ['fly', 'character'] } },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'load_gltf',
      description: 'Import a glTF/GLB from http(s) or site-relative URL into the scene (async).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['url'],
        properties: {
          url: { type: 'string' },
          x: { type: 'number', default: 0 },
          y: { type: 'number', default: 0 },
          z: { type: 'number', default: 0 },
          scale: { type: 'number', minimum: 0.01, maximum: 100, default: 1 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'import_asset',
      description:
        'PackLatch: latch a user-owned cross-engine asset (glTF/GLB/FBX/extracted Unity). Raw .uasset/.unitypackage → needs_export recipe. Paid licenses stay with user; no DRM strip.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['source'],
        properties: {
          source: { type: 'string' },
          format: {
            type: 'string',
            enum: [
              'gltf',
              'glb',
              'fbx',
              'unity_extract',
              'unitypackage',
              'uasset',
              'godot',
              'bevy',
            ],
          },
          engine: { type: 'string', enum: ['unity', 'unreal', 'godot', 'bevy', 'generic'] },
          content: { type: 'string', description: 'Optional inline bytes/text for sniff' },
          license_ack: {
            type: 'boolean',
            default: false,
            description: 'Required for marketplace-sourced imports',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'list_imported',
      description: 'PackLatch: list latched assets, prefab binds, and supported formats.',
      parameters: { type: 'object', additionalProperties: false, properties: {} },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'bind_prefab',
      description:
        'PackLatch: bind a latched asset to a prefab name and/or entity (spawn=true creates entity).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['asset_id'],
        properties: {
          asset_id: { type: 'string' },
          prefab: { type: 'string', default: 'gltf' },
          id: { type: 'number' },
          spawn: { type: 'boolean', default: false },
          x: { type: 'number', default: 0 },
          y: { type: 'number', default: 0 },
          z: { type: 'number', default: 0 },
          scale: { type: 'number', minimum: 0.01, maximum: 100, default: 1 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'cluster_latch',
      description:
        'ClusterLatch: dense mesh cluster bind+hash + world_hash (NOT Nanite). Agent LOD/cluster recipes for density verify.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: { type: 'string', description: 'Cluster / LOD recipe id' },
          triangles: {
            type: 'integer',
            minimum: 0,
            default: 1000,
            description: 'Triangle estimate for the cluster',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'pack_latch',
      description:
        'PackLatch one-shot: import+bind in one RTT (adoption bar vs Unity/Unreal AssetDB+MCP). Prefer over multi-tool import loops.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['source'],
        properties: {
          source: { type: 'string' },
          format: {
            type: 'string',
            enum: [
              'gltf',
              'glb',
              'fbx',
              'unity_extract',
              'unitypackage',
              'uasset',
              'godot',
              'bevy',
            ],
          },
          engine: { type: 'string', enum: ['unity', 'unreal', 'godot', 'bevy', 'generic'] },
          license_ack: { type: 'boolean', default: false },
          prefab: { type: 'string', default: 'gltf' },
          spawn: { type: 'boolean', default: false },
          x: { type: 'number', default: 0 },
          y: { type: 'number', default: 0 },
          z: { type: 'number', default: 0 },
          scale: { type: 'number', minimum: 0.01, maximum: 100, default: 1 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'pack_seal',
      description:
        'PackLatch++: multi-engine pack batch latch+bind + pack_hash/world_hash verify. Beats AssetDB/Fab MCP hops.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          packs: {
            type: 'array',
            items: {
              type: 'object',
              additionalProperties: false,
              required: ['source'],
              properties: {
                source: { type: 'string' },
                format: { type: 'string' },
                engine: { type: 'string' },
                prefab: { type: 'string' },
                license_ack: { type: 'boolean' },
                spawn: { type: 'boolean' },
                x: { type: 'number' },
                y: { type: 'number' },
                z: { type: 'number' },
              },
            },
          },
          source: { type: 'string', description: 'Single-pack shorthand' },
          format: { type: 'string' },
          license_ack: { type: 'boolean', default: false },
          prefab: { type: 'string' },
          spawn: { type: 'boolean' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'gen_op',
      description:
        'Generator opcode: procedural mesh/material/sfx/vfx/hud with hash tags (not Spark/Canvas panels).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['op'],
        properties: {
          op: { type: 'string', enum: ['mesh', 'material', 'sfx', 'vfx', 'hud'] },
          recipe: { type: 'string' },
          id: { type: 'integer' },
          x: { type: 'number' },
          y: { type: 'number' },
          z: { type: 'number' },
          scale: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'gen_seal',
      description:
        'Seal generator ops → gen_hash + world_hash closed-loop verify. Optional ops[] batch first.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          ops: {
            type: 'array',
            items: { type: 'object', additionalProperties: true },
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'shade_seal',
      description:
        'ShadeSeal: bake contact AO recipe → shade_hash. NOT GTAO/VSM — agent AO/contact seal, not screen-space AO or variance shadow maps.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          strength: {
            type: 'number',
            minimum: 0,
            maximum: 1,
            default: 0.55,
            description: 'Contact AO strength 0..1',
          },
          radius_cm: {
            type: 'number',
            exclusiveMinimum: 0,
            maximum: 500,
            default: 12,
            description: 'Sample radius in cm',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'wire_latch',
      description:
        'WireLatch: in-process socket/WebRTC stub + CAL checksum seal (not NGO/EOS panels). Keeps lockstep_checksum margins.',
      x_aether_tip:
        'One-shot transport latch — peers≥1 + payload; verify checksum; pair with net_sync/replay_commands for CAL authority.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['peers'],
        properties: {
          peers: { type: 'integer', minimum: 1, maximum: 64 },
          payload: { type: 'string', default: '' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'bounce_bake',
      description:
        'BounceField++: bake compact GI bounce probes → gi_hash + world_hash seal. NOT Lumen — agent probe GI, not hardware RT.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['probes'],
        properties: {
          probes: {
            type: 'array',
            description: '[x,y,z,energy_centi] or {x,y,z,e}',
            items: {
              oneOf: [
                { type: 'array', items: { type: 'integer' }, minItems: 4, maxItems: 4 },
                {
                  type: 'object',
                  additionalProperties: false,
                  required: ['x', 'z'],
                  properties: {
                    x: { type: 'integer' },
                    y: { type: 'integer' },
                    z: { type: 'integer' },
                    e: { type: 'integer' },
                    energy_centi: { type: 'integer' },
                  },
                },
              ],
            },
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'height_stamp',
      description:
        'HeightIntent: stamp a sparse heightfield peak patch and seal field_hash+world_hash (not Landscape/Terrain editors).',
      x_aether_tip:
        'One-shot height authoring — sparse stamps keep density_fps honest; pair with rebuild_nav if nav needed.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['width', 'depth'],
        properties: {
          width: { type: 'integer', minimum: 1, maximum: 256 },
          depth: { type: 'integer', minimum: 1, maximum: 256 },
          peak_cm: { type: 'integer', default: 100 },
          cx: { type: 'integer', minimum: 0, default: 0 },
          cz: { type: 'integer', minimum: 0, default: 0 },
          radius: { type: 'integer', minimum: 1, maximum: 256, default: 1 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'sound_op',
      description:
        'SoundLatch: spatial cue on a mixer bus (not Wwise/FMOD/AudioMixer panels). Optional gain mutates bus.',
      x_aether_tip: 'Prefer sound_seal({ops:[…]}) for closed-loop world_hash verify.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          cue: {
            type: 'string',
            enum: ['blip', 'thump', 'chime', 'whoosh', 'hit'],
          },
          sound: { type: 'string', description: 'Alias for cue' },
          bus: {
            type: 'string',
            enum: ['master', 'sfx', 'ui', 'music', 'ambience'],
            default: 'sfx',
          },
          x: { type: 'number' },
          y: { type: 'number' },
          z: { type: 'number' },
          rolloff: { type: 'number', default: 1 },
          gain: { type: 'number', minimum: 0, maximum: 1 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'sound_seal',
      description:
        'Seal spatial cues + mixer/listener → sound_hash + world_hash. Optional ops[] batch first.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          ops: {
            type: 'array',
            items: { type: 'object', additionalProperties: true },
          },
          listener_x: { type: 'number' },
          listener_y: { type: 'number' },
          listener_z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'hud_op',
      description:
        'HudCompose: set HUD widget state (not UMG/uGUI/Control editor panels).',
      x_aether_tip: 'Prefer hud_seal({ops:[…]}) for closed-loop world_hash verify.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          widget: {
            type: 'string',
            enum: ['health', 'score', 'crosshair', 'prompt', 'meter', 'toast', 'minimap'],
          },
          recipe: { type: 'string', description: 'Alias for widget' },
          value: { type: 'number' },
          visible: { type: 'boolean', default: true },
          anchor: { type: 'string' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'hud_seal',
      description:
        'Seal HUD widgets → hud_hash + world_hash closed-loop verify. Optional ops[] batch first.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          ops: {
            type: 'array',
            items: { type: 'object', additionalProperties: true },
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'bb_set',
      description: 'Set agent blackboard key (cross-tool memory).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['key', 'value'],
        properties: { key: { type: 'string' }, value: {} },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'bb_get',
      description: 'Read agent blackboard key.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['key'],
        properties: { key: { type: 'string' } },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'bb_list',
      description: 'List blackboard keys + snapshot.',
      parameters: { type: 'object', additionalProperties: false, properties: {} },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'pathfind',
      description: 'A* + funnel-smoothed path on XZ nav grid between two points.',
      x_aether_tip: 'LaneBake path; rebuild_nav if stale after scene load.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['fx', 'fz', 'tx', 'tz'],
        properties: {
          fx: { type: 'number' },
          fz: { type: 'number' },
          tx: { type: 'number' },
          tz: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'path_follow',
      description: 'Pathfind then steer an entity along the smoothed path each frame.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'fx', 'fz', 'tx', 'tz'],
        properties: {
          id: { type: 'integer' },
          fx: { type: 'number' },
          fz: { type: 'number' },
          tx: { type: 'number' },
          tz: { type: 'number' },
          speed: { type: 'number', minimum: 0.1, maximum: 40, default: 4 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'lockstep_tick',
      description:
        'CAL lockstep: submit peer actions, compact FNV world fingerprint checksum, advance tick.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          actions: {
            type: 'object',
            additionalProperties: true,
            description: 'Opaque action payload for this tick',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'net_sync',
      description:
        'CAL production sync: pack command-log batch + lockstep checksum + interest delta. Returns checksum_ms and bandwidth_bytes.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          radius: { type: 'number', minimum: 1, maximum: 200, default: 40 },
          actions: { type: 'object', additionalProperties: true },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'replay_commands',
      description:
        'Replay sealed agent command steps; optional expect_hash for fidelity (CAL authority path).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['steps'],
        properties: {
          steps: {
            type: 'array',
            minItems: 1,
            maxItems: 256,
            items: {
              type: 'object',
              additionalProperties: false,
              required: ['tool'],
              properties: {
                tool: { type: 'string' },
                args: { type: 'object', additionalProperties: true },
              },
            },
          },
          expect_hash: { type: 'string' },
          keep: { type: 'boolean', default: false },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'command_log',
      description: 'Read the append-only agent command log (replay / audit fingerprint).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          limit: { type: 'integer', minimum: 1, maximum: 256, default: 32 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'attach_patrol',
      description: 'Attach a patrol behavior tree that path_follows between two points.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'ax', 'az', 'bx', 'bz'],
        properties: {
          id: { type: 'integer' },
          ax: { type: 'number' },
          az: { type: 'number' },
          bx: { type: 'number' },
          bz: { type: 'number' },
          wait: { type: 'number', minimum: 0, maximum: 30, default: 1 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'flow_build',
      description: 'Build a Dijkstra flow field toward a goal (multi-agent steering).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['x', 'z'],
        properties: {
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'flow_follow',
      description: 'Steer entity ids along the current flow field each frame.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['ids'],
        properties: {
          ids: { type: 'array', items: { type: 'integer' }, minItems: 1, maxItems: 128 },
          speed: { type: 'number', minimum: 0.1, maximum: 40, default: 4 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'build_navmesh',
      description: 'Build polygonal navmesh (demo arena grid) with portal links.',
      parameters: { type: 'object', additionalProperties: false, properties: {} },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'navmesh_path',
      description: 'Path on polygonal navmesh with portal funnel smoothing.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['fx', 'fz', 'tx', 'tz'],
        properties: {
          fx: { type: 'number' },
          fz: { type: 'number' },
          tx: { type: 'number' },
          tz: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'clip_graph_define',
      description:
        'Agent motion recipe: define clip graph on glTF entity (nodes, 1D blends, gated edges). Prefer over AnimBP.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'nodes'],
        properties: {
          id: { type: 'integer' },
          nodes: {
            type: 'array',
            minItems: 1,
            items: {
              type: 'object',
              required: ['name'],
              properties: {
                name: { type: 'string' },
                clip: { type: 'string' },
                loop: { type: 'boolean' },
                speed: { type: 'number' },
                blend: {
                  type: 'object',
                  required: ['a', 'b', 'param'],
                  properties: {
                    a: { type: 'string' },
                    b: { type: 'string' },
                    param: { type: 'string' },
                  },
                },
              },
            },
          },
          edges: {
            type: 'array',
            items: {
              type: 'object',
              required: ['from', 'to'],
              properties: {
                from: { type: 'string' },
                to: { type: 'string' },
                fade: { type: 'number' },
                when_param: { type: 'string' },
                when_gte: { type: 'number' },
                when_lte: { type: 'number' },
              },
            },
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'clip_play',
      description:
        'Play a graph node or raw clip with optional fade/blend; state feeds world_hash for verify.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: { type: 'integer' },
          node: { type: 'string' },
          clip: { type: 'string' },
          force: { type: 'boolean', default: false },
          fade: { type: 'number' },
          blend: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'clip_blend',
      description: 'Set named blend param(s) on an agent motion recipe (0..1). Hash-verifiable.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: { type: 'integer' },
          param: { type: 'string' },
          value: { type: 'number' },
          params: { type: 'object', additionalProperties: { type: 'number' } },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'skeleton_bind',
      description:
        'PoseSeal: bind compact joint token skeleton (default humanoid-8). Not an AnimBP rig editor.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: { type: 'integer' },
          joints: { type: 'array', items: { type: 'string' }, minItems: 1, maxItems: 64 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'clip_recipe',
      description:
        'PoseSeal compact loco recipe (idle/walk/run + 1D speed). Few dozen author tokens vs AnimBP MCP dumps.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: { type: 'integer' },
          recipe: { type: 'string', default: 'loco' },
          idle: { type: 'string' },
          walk: { type: 'string' },
          run: { type: 'string' },
          param: { type: 'string', default: 'speed' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'pose_seal',
      description:
        'PoseSeal: sample joints → FNV pose_hash + world_hash closed-loop verify (not screenshot AnimBP verify).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: { type: 'integer' },
          t: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'define_clip_graph',
      description: 'Alias of clip_graph_define (legacy).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'nodes'],
        properties: {
          id: { type: 'integer' },
          nodes: {
            type: 'array',
            minItems: 1,
            items: {
              type: 'object',
              required: ['name'],
              properties: {
                name: { type: 'string' },
                clip: { type: 'string' },
                loop: { type: 'boolean' },
                speed: { type: 'number' },
                blend: {
                  type: 'object',
                  required: ['a', 'b', 'param'],
                  properties: {
                    a: { type: 'string' },
                    b: { type: 'string' },
                    param: { type: 'string' },
                  },
                },
              },
            },
          },
          edges: {
            type: 'array',
            items: {
              type: 'object',
              required: ['from', 'to'],
              properties: {
                from: { type: 'string' },
                to: { type: 'string' },
                fade: { type: 'number' },
                when_param: { type: 'string' },
                when_gte: { type: 'number' },
                when_lte: { type: 'number' },
              },
            },
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'clip_graph_go',
      description: 'Alias of clip_play with node (legacy).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'node'],
        properties: {
          id: { type: 'integer' },
          node: { type: 'string' },
          force: { type: 'boolean', default: false },
        },
      },
    },
  },

  {
    type: 'function' as const,
    function: {
      name: 'editor_enable',
      description:
        'Toggle agent editor sticky-selection overlay (not a DCC suite). Pair with undo_checkpoint/world_hash.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: { enabled: { type: 'boolean', default: true } },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'editor_select',
      description:
        'Select entity by id (null clears). Returns world_hash for closed-loop verify.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: { id: { type: ['integer', 'null'] } },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'editor_pick',
      description: 'Raycast-select entity from NDC coords (-1..1). Returns world_hash.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['x', 'y'],
        properties: {
          x: { type: 'number', minimum: -1, maximum: 1 },
          y: { type: 'number', minimum: -1, maximum: 1 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'editor_translate',
      description: 'Translate selected entity by delta xyz. Returns world_hash.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          dx: { type: 'number', default: 0 },
          dy: { type: 'number', default: 0 },
          dz: { type: 'number', default: 0 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'editor_rotate',
      description: 'Rotate selected entity (radians). Returns world_hash.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          dyaw: { type: 'number', default: 0 },
          dpitch: { type: 'number', default: 0 },
          droll: { type: 'number', default: 0 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'editor_scale',
      description: 'Multiply selected entity scale by factor. Returns world_hash.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['factor'],
        properties: { factor: { type: 'number', minimum: 0.05, maximum: 16 } },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'editor_material',
      description:
        'Set material on sticky selection (prefer over set_material when selected). Returns world_hash.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['material'],
        properties: {
          material: {
            type: 'string',
            enum: ['metal_dark', 'gold_emit', 'teal_glass', 'ember', 'ice', 'ceramic'],
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'editor_apply',
      description:
        'Agent-native one-shot: optional select id + translate/rotate/scale/material; returns world_hash (optional export). Beats MCP multi-round DCC scripting.',
      x_aether_tip: 'One-RTT select+xform+material+hash — beats DCC+MCP loops.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          id: { type: 'integer', description: 'Select this id before mutate (optional if already selected)' },
          dx: { type: 'number', default: 0 },
          dy: { type: 'number', default: 0 },
          dz: { type: 'number', default: 0 },
          dyaw: { type: 'number', default: 0 },
          factor: { type: 'number', minimum: 0.05, maximum: 16 },
          material: {
            type: 'string',
            enum: ['metal_dark', 'gold_emit', 'teal_glass', 'ember', 'ice', 'ceramic'],
          },
          export: { type: 'string', description: 'If set, include SceneDoc under export' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'editor_export',
      description: 'Export world as SceneDoc JSON (includes materials). Pair with world_hash/undo.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: { name: { type: 'string' } },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'sim_pause',
      description: 'Freeze sim clock so agents can step deterministically.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: { paused: { type: 'boolean', default: true } },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'sim_resume',
      description: 'Unfreeze sim clock.',
      parameters: { type: 'object', additionalProperties: false, properties: {} },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'sim_step',
      description: 'Advance exactly N seconds of sim time (deterministic agent tests).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          seconds: { type: 'number', minimum: 0, maximum: 2, default: 0.0167 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'play_at',
      description: 'Play a spatial SFX at a world position (HRTF panner).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['name', 'x', 'y', 'z'],
        properties: {
          name: { type: 'string', enum: ['blip', 'thump', 'chime'] },
          x: { type: 'number' },
          y: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'schedule_job',
      description: 'Defer an agent tool call by N frames on the engine job queue.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['tool'],
        properties: {
          name: { type: 'string' },
          tool: { type: 'string' },
          delay: { type: 'integer', minimum: 0, maximum: 600, default: 0 },
          args: { type: 'object', additionalProperties: true },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'set_ssr',
      description: 'Toggle screen-space reflection pass (GI-adjacent, not Lumen).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          enabled: { type: 'boolean', default: true },
          intensity: { type: 'number', minimum: 0, maximum: 1, default: 0.26 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'set_exposure',
      description: 'Set ACES exposure; auto=true lets fps nudge exposure each frame.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          value: { type: 'number', minimum: 0.2, maximum: 3, default: 1.05 },
          auto: { type: 'boolean', default: true },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'net_predict',
      description: 'Client-predict entity pose from last authoritative replica sample.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: { id: { type: 'integer' } },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'net_interp_push',
      description: 'Push a pose sample into the delayed interpolation buffer.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'y', 'z'],
        properties: {
          id: { type: 'integer' },
          x: { type: 'number' },
          y: { type: 'number' },
          z: { type: 'number' },
          t: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'net_interp_sample',
      description: 'Sample delayed-interpolated pose for an entity.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: { id: { type: 'integer' } },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'rebuild_nav',
      description:
        'LaneBake (MIT Recast-class): rebuild grid + dirty-AABB heightfield navmesh. Optional dirty AABB for incremental rebake.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          x0: { type: 'number', description: 'Dirty AABB min x (world)' },
          z0: { type: 'number', description: 'Dirty AABB min z' },
          x1: { type: 'number', description: 'Dirty AABB max x' },
          z1: { type: 'number', description: 'Dirty AABB max z' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'optimize',
      description: 'Auto-tune quality from fps, slow far anims, rebuild nav. Call when fps drops.',
      parameters: { type: 'object', additionalProperties: false, properties: {} },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'attach_script',
      description: 'Attach a builtin behavior script to an entity.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'name'],
        properties: {
          id: { type: 'integer' },
          name: { type: 'string', enum: ['spin_y', 'bob', 'seek_origin', 'pulse_scale'] },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'list_scripts',
      description: 'List builtin script names.',
      parameters: { type: 'object', additionalProperties: false, properties: {} },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'set_bus_gain',
      description: 'Set audio bus gain 0..1.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['channel', 'value'],
        properties: {
          channel: { type: 'string', enum: ['master', 'sfx', 'ui', 'music', 'ambience'] },
          value: { type: 'number', minimum: 0, maximum: 1 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'sim_stats',
      description: 'Physics backend (wasm|js), slot count, script catalog, GTAO flag.',
      parameters: { type: 'object', additionalProperties: false, properties: {} },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'play_gltf_clip',
      description: 'Play an AnimationClip embedded in a loaded glTF entity.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'clip'],
        properties: {
          id: { type: 'integer' },
          clip: { type: 'string' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'publish_replica',
      description:
        'CAL recovery: interest-filtered delta (+ snapshot) on ReplicaBus. Prefer net_sync for production wire.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          radius: { type: 'number', minimum: 1, maximum: 200, default: 40 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'enable_worker_physics',
      description: 'Start off-main-thread physics worker bridge (experimental).',
      parameters: { type: 'object', additionalProperties: false, properties: {} },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'undo_checkpoint',
      description:
        'Push a world restore point before mutations (agent-safe undo vs opaque editor history).',
      x_aether_tip: 'Snapshot before risky mutate; undo restores.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          label: { type: 'string', default: 'checkpoint' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'undo',
      description: 'Restore the last undo_checkpoint (pops stack).',
      parameters: { type: 'object', additionalProperties: false, properties: {} },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'undo_status',
      description: 'Undo stack depth and top label (cheap).',
      parameters: { type: 'object', additionalProperties: false, properties: {} },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'world_hash',
      description:
        'FNV-1a fingerprint of entities+scene (prefer over capture_frame for verify loops).',
      x_aether_tip: 'Couple with undo_checkpoint for closed-loop verify.',
      parameters: { type: 'object', additionalProperties: false, properties: {} },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'stability_soak',
      description:
        'Tool-loop lockstep soak: seeded fuzz of aether.call ops; twin replay must agree on world_hash (crash-free gate). Prefer native CI bench for full twin ToolRuntime.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          seed: { type: 'integer', minimum: 0, default: 11433060 },
          steps: { type: 'integer', minimum: 1, maximum: 10000, default: 256 },
          checkpoint_every: { type: 'integer', minimum: 1, maximum: 1000, default: 16 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'capture_frame',
      description:
        'JPEG data URL of the viewport (token-heavy — prefer observe/world_hash). Max width caps size.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          max_width: { type: 'integer', minimum: 64, maximum: 1920, default: 640 },
          quality: { type: 'number', minimum: 0.1, maximum: 1, default: 0.72 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'inject_key',
      description: 'Inject KeyboardEvent.code for playtest (e.g. KeyW, Space).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['code'],
        properties: {
          code: { type: 'string' },
          down: { type: 'boolean', default: true },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'inject_look',
      description: 'Inject look delta (pointer-lock style) for agent playtest.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          dx: { type: 'number', default: 0 },
          dy: { type: 'number', default: 0 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'check_goal',
      description:
        'Aether-native win check: tag proximity (player→goal). Prefer over editor trigger volumes.',
      x_aether_tip: 'Aether-native win check — tags + radius, not editor triggers.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          player_tag: { type: 'string', default: 'player' },
          goal_tag: { type: 'string', default: 'goal' },
          radius: { type: 'number', minimum: 0.1, maximum: 40, default: 2.5 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'set_weave',
      description:
        'Intent Weave cadence: latch_hz (authoritative) vs present_hz (display). Not DLSS/FSR FG — authored motion presents; world_hash unchanged.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          enabled: { type: 'boolean', default: true },
          latch_hz: { type: 'number', minimum: 1, maximum: 240, default: 30 },
          present_hz: { type: 'number', minimum: 1, maximum: 480, default: 120 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'weave_stats',
      description:
        'Intent Weave add-latency + present FPS (authored intent path; not optical-flow FG).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {},
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'convert_unity_pack',
      description:
        'Register a Unity Asset Store pack from user-exported glTF/FBX/textures into Aether prefab catalog. Refuses .unitypackage/AssetBundles — use official Unity export. No DRM crack.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          prefab: { type: 'string', description: 'Catalog prefab id' },
          mesh: { type: 'string', description: 'Exported .gltf/.glb/.fbx path or stub://clips' },
          url: { type: 'string' },
          fbx: { type: 'string' },
          gltf: { type: 'string' },
          textures: { type: 'array', items: { type: 'string' } },
          clips: { type: 'array', items: { type: 'string' } },
          assets: {
            type: 'array',
            items: {
              oneOf: [
                { type: 'string' },
                {
                  type: 'object',
                  properties: { path: { type: 'string' }, url: { type: 'string' } },
                },
              ],
            },
          },
          spawn: { type: 'boolean', default: false },
          x: { type: 'number', default: 0 },
          y: { type: 'number', default: 0 },
          z: { type: 'number', default: 0 },
          scale: { type: 'number', minimum: 0.01, maximum: 100, default: 1 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'convert_unreal_export',
      description:
        'Register an Unreal Marketplace pack from official editor export (glTF/FBX/textures). Refuses encrypted .uasset/.umap/.pak — never cracked.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          prefab: { type: 'string' },
          mesh: { type: 'string' },
          url: { type: 'string' },
          fbx: { type: 'string' },
          gltf: { type: 'string' },
          textures: { type: 'array', items: { type: 'string' } },
          clips: { type: 'array', items: { type: 'string' } },
          assets: {
            type: 'array',
            items: {
              oneOf: [
                { type: 'string' },
                {
                  type: 'object',
                  properties: { path: { type: 'string' }, url: { type: 'string' } },
                },
              ],
            },
          },
          spawn: { type: 'boolean', default: false },
          x: { type: 'number', default: 0 },
          y: { type: 'number', default: 0 },
          z: { type: 'number', default: 0 },
          scale: { type: 'number', minimum: 0.01, maximum: 100, default: 1 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'import_paid_pack',
      description:
        'Generic paid-store import: source=unity|unreal + exported mesh/textures → catalog. Legal export only; DRM formats return official export recipes.',
      x_aether_tip: 'Never pass .uasset/.unitypackage — export glTF/FBX first; repair_from_error maps DRM refuses.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          source: {
            type: 'string',
            description: 'unity_asset_store | unreal_marketplace | paid_pack',
          },
          prefab: { type: 'string' },
          mesh: { type: 'string' },
          url: { type: 'string' },
          textures: { type: 'array', items: { type: 'string' } },
          clips: { type: 'array', items: { type: 'string' } },
          assets: { type: 'array' },
          spawn: { type: 'boolean', default: false },
          x: { type: 'number', default: 0 },
          y: { type: 'number', default: 0 },
          z: { type: 'number', default: 0 },
          scale: { type: 'number', minimum: 0.01, maximum: 100, default: 1 },
        },
      },
    },
  },
  // Agent Ease Kit (append-only)
  {
    type: 'function' as const,
    function: {
      name: 'boot_playable',
      description:
        'One-shot playable: load scene + character mode + camera + digest observe. Prefer over multi-step MCP/PIE babysitting. Outer steps_to_playable = 1.',
      x_aether_tip: 'Easiest path to a playable scene — one agent call. Pass goal keywords (neon/arena/vault/agent_demo).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          goal: {
            type: 'string',
            minLength: 1,
            maxLength: 240,
            description: 'e.g. "neon yard", "playable demo", "arena"',
            default: 'playable demo',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'ship_playable',
      description:
        'One call: boot a scene, play a tick, publish a sealed replica. Outer steps_to_playable = 1. Competitors split editor play and export.',
      x_aether_tip: 'Full loop (boot→scene→play→publish). Use goal "aaa slice" to win agent_demo, or "neon yard" to cruise.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          goal: {
            type: 'string',
            minLength: 1,
            maxLength: 240,
            description: 'aaa slice | orb rush | neon yard | arena',
            default: 'aaa slice',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'repair_from_error',
      description:
        'Map a tool failure to recovery steps (and optionally execute). Uses last error if error omitted. Agent-native self-heal — not editor dialogs.',
      x_aether_tip: 'On any tool fail: repair_from_error({execute:true}) before inventing a new plan.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          error: { type: 'string', description: 'Error text; defaults to last tool failure' },
          execute: {
            type: 'boolean',
            default: false,
            description: 'Run recovery steps now (skip DRM refuse recipes)',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'ease_measure',
      description:
        'Measure agent-ease axes: steps_to_playable, agent_self_heal_rate, schema_clarity_index vs literature Unity/Unreal/Bevy/Godot baselines.',
      x_aether_tip: 'Bench/scorecard helper — not needed in normal authoring loops.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          tipped: { type: 'integer', minimum: 0, description: 'Override tipped-tool count' },
          total: { type: 'integer', minimum: 1, description: 'Override tool_count' },
        },
      },
    },
  },
  // Competitor memo AE-48 invents 1–3
  {
    type: 'function' as const,
    function: {
      name: 'prompt_seal',
      description:
        'One surface: prompt → plan/boot steps → seal with world_hash + digest. Spark-class UX with agent-grade verify (not credit gen / MCP hops).',
      x_aether_tip: 'Prefer over Spark-style prompt→play when you need a sealed world_hash.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          prompt: { type: 'string', minLength: 1, maxLength: 240 },
          goal: { type: 'string', description: 'Alias for prompt' },
          on_fail: { type: 'string', enum: ['keep', 'rollback'], default: 'rollback' },
          token_budget: { type: 'integer', minimum: 32, maximum: 4096, default: 512 },
          expect_hash: { type: 'string' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'skill_graph',
      description:
        'Compile goal → minimal tool DAG + recover edges (auto-heal recipes). Beats Unity 7 CLI skill sprawl / UE6 Tool Search.',
      x_aether_tip: 'Inspect graph.recover before execute; feed nodes to run_plan or call tools in edge order.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          goal: { type: 'string', minLength: 1, maxLength: 240 },
          prompt: { type: 'string', description: 'Alias for goal' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'skill_latch',
      description:
        'SkillLatch: compile+execute skill_graph (+ optional human_steps co-seat) → world_hash. Beats Unity 7 Hub/CLI/CoreCLR/Pipeline — one outer call.',
      x_aether_tip:
        'Prefer skill_latch over unity-style CLI skill install+eval. Pass human_steps for agents+humans same seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          goal: { type: 'string', minLength: 1, maxLength: 240 },
          prompt: { type: 'string', description: 'Alias for goal' },
          human_steps: {
            type: 'array',
            description: 'Optional human co-contributor tool steps (same DAG/seal as agent).',
            items: {
              type: 'object',
              properties: {
                tool: { type: 'string' },
                args: { type: 'object' },
              },
            },
          },
          execute: { type: 'boolean', default: true },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'world_memory',
      description:
        'Named digest world-memory slots (remember/recall/list/forget). Replaces Editor RAG/Knowledge Base for agent loops.',
      x_aether_tip: 'remember after seal; recall({key:"last_seal"}) instead of re-observing full world.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          op: {
            type: 'string',
            enum: ['remember', 'recall', 'list', 'forget'],
            default: 'list',
          },
          key: { type: 'string', default: 'default' },
          token_budget: { type: 'integer', minimum: 32, maximum: 4096, default: 256 },
        },
      },
    },
  },

  {
    type: 'function' as const,
    function: {
      name: 'scene_port',
      description:
        'Port Unity/Godot scene or prefab structure export → Aether spawn/script plan. Legal JSON/.tscn text only — refuses .unitypackage/.dll.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          engine: { type: 'string', description: 'unity | godot | generic' },
          source: { type: 'string' },
          content: {},
          apply: { type: 'boolean', default: false },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'blueprint_latch',
      description:
        'Latch Unreal Blueprint/level JSON export → run_plan steps. Refuses .umap/.uasset/.pak — official export only.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          engine: { type: 'string', default: 'unreal' },
          source: { type: 'string' },
          content: {},
          apply: { type: 'boolean', default: false },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'gdscript_map',
      description:
        'Map Godot .tscn / GDScript stubs → Aether attach_script/patrol tools. No GDScript VM.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          engine: { type: 'string', default: 'godot' },
          source: { type: 'string' },
          content: {},
          apply: { type: 'boolean', default: false },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'bevy_schedule_bridge',
      description:
        'Bridge Bevy schedule/system export → ecs_compose / rebuild_nav / enable_physics. Not Bevy plugin parity.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          engine: { type: 'string', default: 'bevy' },
          source: { type: 'string' },
          content: {},
          apply: { type: 'boolean', default: false },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'game_port',
      description:
        'One-shot GamePort: detect engine → scene_port / blueprint_latch / gdscript_map / bevy_schedule_bridge. Optional apply:true. Assets still via PackLatch.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          engine: { type: 'string', description: 'unity | unreal | godot | bevy' },
          technique: { type: 'string' },
          source: { type: 'string' },
          content: {},
          apply: { type: 'boolean', default: false },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'script_load',
      description:
        'RuneLatch: load/replace a named JSON op script (allowlisted tools). Hot — no editor, no recompile.',
      x_aether_tip:
        'Agent-native scripts: script_load → script_edit → script_run({expect_hash}) beats GDScript/C#/Bevy recompile loops.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['name', 'ops'],
        properties: {
          name: { type: 'string', minLength: 1, maxLength: 64 },
          ops: {
            type: 'array',
            minItems: 1,
            maxItems: 64,
            items: {
              type: 'object',
              required: ['tool'],
              properties: {
                tool: {
                  type: 'string',
                  enum: [
                    'spawn',
                    'despawn',
                    'set_transform',
                    'set_material',
                    'set_mood',
                    'set_camera',
                    'attach_script',
                    'enable_physics',
                    'impulse',
                    'bb_set',
                    'observe',
                    'world_hash',
                  ],
                },
                args: { type: 'object', additionalProperties: true },
              },
            },
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'script_edit',
      description:
        'RuneLatch: patch a loaded script (ops replace | append | set_at). In-process — no GDScript reload / C# domain reload.',
      x_aether_tip: 'Prefer append/set_at for small patches; then script_run for world_hash verify.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['name'],
        properties: {
          name: { type: 'string', minLength: 1, maxLength: 64 },
          ops: { type: 'array', items: { type: 'object', additionalProperties: true } },
          append: { type: 'array', items: { type: 'object', additionalProperties: true } },
          set_at: {
            type: 'object',
            properties: {
              i: { type: 'integer', minimum: 0 },
              op: { type: 'object', additionalProperties: true },
            },
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'script_run',
      description:
        'RuneLatch: execute script ops via aether.call + return world_hash. Optional inline ops/edit + expect_hash. Beats Bevy recompile-to-test.',
      x_aether_tip:
        'Closed loop: script_run({name, expect_hash}) after edit; or one-shot script_run({name, ops}).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          name: { type: 'string', default: 'inline' },
          ops: { type: 'array', items: { type: 'object', additionalProperties: true } },
          append: { type: 'array', items: { type: 'object', additionalProperties: true } },
          edit_ops: { type: 'array', items: { type: 'object', additionalProperties: true } },
          set_at: { type: 'object', additionalProperties: true },
          expect_hash: { type: 'string', description: 'Fail if world_hash mismatches' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'script_list',
      description: 'RuneLatch: list loaded hot scripts (name/ops/rev) + allowlisted ops.',
      x_aether_tip: 'Discovery before script_edit; distinct from list_scripts (builtin spin/bob).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {},
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'host_connect',
      description:
        'HostConnect: shared bridge + Claude/Codex/Cursor adapters ↔ aether.call / tools.json. NOT Unity/Unreal Hub AI plugins. op=seal|schemas|invoke|adapters.',
      x_aether_tip:
        'Seal a host binding, export host-shaped schemas, or invoke a host tool-call through the bridge.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          op: {
            type: 'string',
            enum: ['seal', 'schemas', 'invoke', 'adapters'],
            default: 'seal',
          },
          id: { type: 'string', description: 'Binding id (seal)' },
          host: {
            type: 'string',
            enum: ['claude', 'codex', 'cursor'],
            description: 'Host adapter',
          },
          mode: {
            type: 'string',
            enum: ['tools', 'mcp', 'both'],
            default: 'both',
          },
          call: {
            type: 'object',
            description: 'Host tool-call envelope (invoke)',
            additionalProperties: true,
          },
          envelope: {
            type: 'object',
            description: 'Alias of call',
            additionalProperties: true,
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'breachseal_latch',
      description:
        'BreachsealLatch: post-breach seal-off recipe → breachseal_hash. NOT UE/Unity breach-seal panels — id+barrier+hold seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'barrier', 'hold'],
        properties: {
          id: {
            type: 'string',
            description: 'Breachseal context id',
          },
          barrier: {
            type: 'string',
            enum: ['foam', 'gate', 'net'],
            description: 'Seal barrier type',
          },
          hold: {
            type: 'string',
            enum: ['temp', 'secure', 'permanent'],
            description: 'Hold duration class',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'coverfire_latch',
      description:
        'CoverfireLatch: covering-fire seal → coverfire_hash. NOT UE/Unity cover-fire panels — agent id+pattern+intensity seal.',
      x_aether_tip:
        'One-shot cover fire — id + pattern + intensity; verify coverfire_hash; keeps agent_ease.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'pattern', 'intensity'],
        properties: {
          id: { type: 'string', description: 'Coverfire id (e.g. lane_a)' },
          pattern: {
            type: 'string',
            enum: ['sweep', 'pin', 'arc'],
            description: 'Fire pattern',
          },
          intensity: {
            type: 'string',
            enum: ['light', 'medium', 'heavy'],
            description: 'Fire intensity',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'houdini_connect',
      description:
        'HoudiniConnect: Houdini→glTF seal/export/invoke/verify feeding GltfLatch. NOT Houdini DCC sync panels. Sibling of BlenderConnect/MayaConnect. op=seal|export|invoke|verify.',
      x_aether_tip:
        'Prefer houdini_export one-shot. Or op=invoke with source=stub://fx or file://fx.hip.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          op: {
            type: 'string',
            enum: ['seal', 'export', 'invoke', 'verify'],
            default: 'seal',
          },
          id: { type: 'string', description: 'Binding id (seal)' },
          source: {
            type: 'string',
            description:
              'hip|bgeo|stub|pack (seal) or stub:// / pack:// / file://.hip|.bgeo (export/invoke)',
          },
          mode: {
            type: 'string',
            enum: ['export', 'import', 'roundtrip'],
            default: 'export',
          },
          latch: { type: 'boolean', default: true },
          verify: { type: 'boolean', default: true },
          spawn: { type: 'boolean', default: true },
          mesh_hash: { type: 'string', description: 'Expected mesh_hash (verify)' },
          x: { type: 'number', default: 0 },
          y: { type: 'number', default: 0 },
          z: { type: 'number', default: 0 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'houdini_export',
      description:
        'One-shot HoudiniConnect: stub/hip/bgeo → glTF → GltfLatch + mesh/world hash verify. Beats Houdini→Unity FBX / Houdini→UE Interchange panels.',
      x_aether_tip:
        'source=stub://fx or file://fx.hip. Defaults latch+verify. Fixture proves seal without Houdini install.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['source'],
        properties: {
          source: { type: 'string' },
          latch: { type: 'boolean', default: true },
          verify: { type: 'boolean', default: true },
          spawn: { type: 'boolean', default: true },
          x: { type: 'number', default: 0 },
          y: { type: 'number', default: 0 },
          z: { type: 'number', default: 0 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'substance_connect',
      description:
        'SubstanceConnect: Substance→glTF seal/export/invoke/verify feeding GltfLatch. NOT Substance DCC sync panels. Sibling of BlenderConnect/MayaConnect. op=seal|export|invoke|verify.',
      x_aether_tip:
        'Prefer substance_export one-shot. Or op=invoke with source=stub://fx or file://mat.sbsar.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          op: {
            type: 'string',
            enum: ['seal', 'export', 'invoke', 'verify'],
            default: 'seal',
          },
          id: { type: 'string', description: 'Binding id (seal)' },
          source: {
            type: 'string',
            description:
              'sbsar|sbs|stub|pack (seal) or stub:// / pack:// / file://.sbsar|.sbs (export/invoke)',
          },
          mode: {
            type: 'string',
            enum: ['export', 'import', 'roundtrip'],
            default: 'export',
          },
          latch: { type: 'boolean', default: true },
          verify: { type: 'boolean', default: true },
          spawn: { type: 'boolean', default: true },
          mesh_hash: { type: 'string', description: 'Expected mesh_hash (verify)' },
          x: { type: 'number', default: 0 },
          y: { type: 'number', default: 0 },
          z: { type: 'number', default: 0 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'substance_export',
      description:
        'One-shot SubstanceConnect: stub/hip/bgeo → glTF → GltfLatch + mesh/world hash verify. Beats Substance→Unity FBX / Substance→UE Interchange panels.',
      x_aether_tip:
        'source=stub://fx or file://mat.sbsar. Defaults latch+verify. Fixture proves seal without Substance install.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['source'],
        properties: {
          source: { type: 'string' },
          latch: { type: 'boolean', default: true },
          verify: { type: 'boolean', default: true },
          spawn: { type: 'boolean', default: true },
          x: { type: 'number', default: 0 },
          y: { type: 'number', default: 0 },
          z: { type: 'number', default: 0 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'breachhold_latch',
      description:
        'BreachholdLatch: breach-and-hold recipe → breachhold_hash. NOT UE/Unity breach-hold panels — id+entry+posture seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'entry', 'posture'],
        properties: {
          id: {
            type: 'string',
            description: 'Breachhold context id',
          },
          entry: {
            type: 'string',
            enum: ['door', 'window', 'wall'],
            description: 'Entry type',
          },
          posture: {
            type: 'string',
            enum: ['stack', 'spread', 'anchor'],
            description: 'Hold posture',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'overwatchfire_latch',
      description:
        'OverwatchfireLatch: overwatch-fire seal → overwatchfire_hash. NOT UE/Unity overwatch-fire panels — agent id+arc+discipline seal.',
      x_aether_tip:
        'One-shot overwatch fire — id + arc + discipline; verify overwatchfire_hash; keeps agent_ease.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'arc', 'discipline'],
        properties: {
          id: { type: 'string', description: 'Overwatchfire id (e.g. ow1)' },
          arc: {
            type: 'string',
            enum: ['narrow', 'sector', 'full'],
            description: 'Watch arc',
          },
          discipline: {
            type: 'string',
            enum: ['hold', 'engage', 'free'],
            description: 'Fire discipline',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'stackup_latch',
      description:
        'StackupLatch: door-stack recipe → stackup_hash. NOT UE/Unity stack panels — id+side+order seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'side', 'order'],
        properties: {
          id: {
            type: 'string',
            description: 'Stackup context id',
          },
          side: {
            type: 'string',
            enum: ['left', 'right', 'both'],
            description: 'Stack side',
          },
          order: {
            type: 'string',
            enum: ['tight', 'loose', 'stagger'],
            description: 'Stack order density',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'slice_latch',
      description:
        'SliceLatch: pie-slice peek seal → slice_hash. NOT UE/Unity slice panels — agent id+angle+pace seal.',
      x_aether_tip:
        'One-shot slice peek — id + angle + pace; verify slice_hash; keeps agent_ease.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'angle', 'pace'],
        properties: {
          id: { type: 'string', description: 'Slice id (e.g. corner)' },
          angle: {
            type: 'string',
            enum: ['narrow', 'wide', 'full'],
            description: 'Peek angle',
          },
          pace: {
            type: 'string',
            enum: ['slow', 'normal', 'fast'],
            description: 'Peek pace',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'doorwedge_latch',
      description:
        'DoorwedgeLatch: door-wedge seal (id+side+hold → doorwedge_hash). NOT UE/Unity door panels.',
      x_aether_tip:
        'One-shot doorwedge_hash seal — beats UE/Unity door panels (agent_doorwedge_latch beats_all).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'side', 'hold'],
        properties: {
          id: { type: 'string', description: 'Doorwedge action id' },
          side: {
            type: 'string',
            enum: ['hinge', 'latch', 'both'],
            description: 'Side hinge|latch|both',
          },
          hold: {
            type: 'string',
            enum: ['soft', 'hard', 'kick'],
            description: 'Hold soft|hard|kick',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'hallclear_latch',
      description:
        'HallclearLatch: hallway-clear seal → hallclear_hash. NOT UE/Unity CQB panels — agent hall clear without CQB UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: {
            type: 'string',
            description: 'Hallclear context id (e.g. hall1)',
          },
          width: {
            type: 'string',
            enum: ['narrow', 'wide', 't'],
            default: 'narrow',
            description: 'Hall width',
          },
          pace: {
            type: 'string',
            enum: ['slow', 'flow', 'dynamic'],
            default: 'flow',
            description: 'Clear pace',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'crisscross_latch',
      description:
        'CrisscrossLatch: crisscross entry seal → crisscross_hash. NOT UE/Unity CQB panels — agent crisscross without CQB UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: {
            type: 'string',
            description: 'Crisscross context id (e.g. x1)',
          },
          lead: {
            type: 'string',
            enum: ['left', 'right', 'point'],
            default: 'point',
            description: 'Lead side',
          },
          pace: {
            type: 'string',
            enum: ['slow', 'flow', 'dynamic'],
            default: 'flow',
            description: 'Entry pace',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'buttonhook_latch',
      description:
        'ButtonhookLatch: buttonhook entry seal (id+hand+pace → buttonhook_hash). NOT UE/Unity CQB panels.',
      x_aether_tip:
        'One-shot buttonhook_hash seal — beats UE/Unity CQB panels (agent_buttonhook_latch beats_all).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'hand', 'pace'],
        properties: {
          id: { type: 'string', description: 'Buttonhook action id' },
          hand: {
            type: 'string',
            enum: ['left', 'right'],
            description: 'Hand left|right',
          },
          pace: {
            type: 'string',
            enum: ['slow', 'flow', 'dynamic'],
            description: 'Pace slow|flow|dynamic',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'limitedpen_latch',
      description:
        'LimitedpenLatch: limited-penetration seal → limitedpen_hash. NOT UE/Unity CQB panels — agent id+depth+cover seal.',
      x_aether_tip:
        'One-shot limited pen — id + depth + cover; verify limitedpen_hash; keeps agent_ease.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'depth', 'cover'],
        properties: {
          id: { type: 'string', description: 'Limitedpen id (e.g. l1)' },
          depth: {
            type: 'string',
            enum: ['one', 'two', 'three'],
            description: 'Penetration depth',
          },
          cover: {
            type: 'string',
            enum: ['none', 'hard', 'soft'],
            description: 'Cover type',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'fbx_connect',
      description:
        'FbxConnect: FBX→glTF seal/export/invoke/verify feeding GltfLatch. NOT Unity/UE FBX import docks. Sibling of BlenderConnect. op=seal|export|invoke|verify.',
      x_aether_tip:
        'Prefer fbx_export one-shot. Or op=invoke with source=stub://hero or file://hero.fbx.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          op: {
            type: 'string',
            enum: ['seal', 'export', 'invoke', 'verify'],
            default: 'seal',
          },
          id: { type: 'string', description: 'Binding id (seal)' },
          source: {
            type: 'string',
            description:
              'fbx|stub|pack (seal) or stub:// / pack:// / file://.fbx (export/invoke)',
          },
          mode: {
            type: 'string',
            enum: ['export', 'import', 'roundtrip'],
            default: 'export',
          },
          latch: { type: 'boolean', default: true },
          verify: { type: 'boolean', default: true },
          spawn: { type: 'boolean', default: true },
          mesh_hash: { type: 'string', description: 'Expected mesh_hash (verify)' },
          x: { type: 'number', default: 0 },
          y: { type: 'number', default: 0 },
          z: { type: 'number', default: 0 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'fbx_export',
      description:
        'One-shot FbxConnect: stub/fbx → glTF → GltfLatch + mesh/world hash verify. Beats Unity FBX Importer / UE FBX Interchange docks.',
      x_aether_tip:
        'source=stub://hero or file://hero.fbx. Defaults latch+verify. Fixture proves seal without FBX SDK.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['source'],
        properties: {
          source: { type: 'string' },
          latch: { type: 'boolean', default: true },
          verify: { type: 'boolean', default: true },
          spawn: { type: 'boolean', default: true },
          x: { type: 'number', default: 0 },
          y: { type: 'number', default: 0 },
          z: { type: 'number', default: 0 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'mirror_latch',
      description:
        'MirrorLatch: mirror-corner seal → mirror_hash. NOT UE/Unity mirror panels — agent corner mirror without panel UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: {
            type: 'string',
            description: 'Mirror context id (e.g. m1)',
          },
          hand: {
            type: 'string',
            enum: ['left', 'right'],
            default: 'left',
            description: 'Corner hand',
          },
          angle: {
            type: 'string',
            enum: ['tight', 'wide', 'check'],
            default: 'tight',
            description: 'Mirror angle',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'threshold_latch',
      description:
        'ThresholdLatch: door-threshold recipe → threshold_hash. NOT UE/Unity threshold panels — id+cross+cover seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'cross', 'cover'],
        properties: {
          id: {
            type: 'string',
            description: 'Threshold context id',
          },
          cross: {
            type: 'string',
            enum: ['step', 'rush', 'hold'],
            description: 'Cross style',
          },
          cover: {
            type: 'string',
            enum: ['none', 'hard', 'soft'],
            description: 'Cover at threshold',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'roomdominate_latch',
      description:
        'RoomdominateLatch: room-dominate seal → roomdominate_hash. NOT UE/Unity CQB panels — agent room dominate without CQB UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: {
            type: 'string',
            description: 'Roomdominate context id (e.g. r1)',
          },
          corners: {
            type: 'string',
            enum: ['near', 'far', 'all'],
            default: 'all',
            description: 'Corner coverage',
          },
          pace: {
            type: 'string',
            enum: ['slow', 'flow', 'dynamic'],
            default: 'flow',
            description: 'Dominate pace',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'deliberate_latch',
      description:
        'DeliberateLatch: deliberate-clear recipe → deliberate_hash. NOT UE/Unity CQB panels — id+sector+pace seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'sector', 'pace'],
        properties: {
          id: {
            type: 'string',
            description: 'Deliberate-clear context id',
          },
          sector: {
            type: 'string',
            enum: ['near', 'mid', 'far'],
            description: 'Clear sector depth',
          },
          pace: {
            type: 'string',
            enum: ['crawl', 'walk', 'bound'],
            description: 'Clear pace',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'strongwall_latch',
      description:
        'StrongwallLatch: strong-wall seal (id+side+hold → strongwall_hash). NOT UE/Unity CQB panels.',
      x_aether_tip:
        'One-shot strongwall_hash seal — beats UE/Unity CQB panels (agent_strongwall_latch beats_all).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'side', 'hold'],
        properties: {
          id: { type: 'string', description: 'Strongwall action id' },
          side: {
            type: 'string',
            enum: ['left', 'right', 'center'],
            description: 'Side left|right|center',
          },
          hold: {
            type: 'string',
            enum: ['brief', 'firm', 'long'],
            description: 'Hold brief|firm|long',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'fatalfunnel_latch',
      description:
        'FatalfunnelLatch: fatal-funnel seal → fatalfunnel_hash. NOT UE/Unity CQB panels — agent funnel seal without CQB UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: {
            type: 'string',
            description: 'Fatalfunnel context id (e.g. f1)',
          },
          depth: {
            type: 'string',
            enum: ['shallow', 'deep', 'long'],
            default: 'deep',
            description: 'Funnel depth',
          },
          pace: {
            type: 'string',
            enum: ['slow', 'flow', 'dynamic'],
            default: 'flow',
            description: 'Seal pace',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'pie_latch',
      description:
        'PieLatch: pieing seal → pie_hash. NOT UE/Unity CQB panels — agent pie without CQB UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: {
            type: 'string',
            description: 'Pie context id (e.g. p1)',
          },
          arc: {
            type: 'string',
            enum: ['narrow', 'wide', 'full'],
            default: 'narrow',
            description: 'Pie arc',
          },
          pace: {
            type: 'string',
            enum: ['slow', 'flow', 'dynamic'],
            default: 'flow',
            description: 'Seal pace',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'dynamic_latch',
      description:
        'DynamicLatch: dynamic-entry seal → dynamic_hash. NOT UE/Unity CQB panels — agent entry without CQB UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: {
            type: 'string',
            description: 'Dynamic entry context id (e.g. d1)',
          },
          speed: {
            type: 'string',
            enum: ['rush', 'burst', 'flood'],
            default: 'rush',
            description: 'Entry speed',
          },
          cover: {
            type: 'string',
            enum: ['none', 'hard', 'soft'],
            default: 'soft',
            description: 'Cover after entry',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'centerfed_latch',
      description:
        'CenterfedLatch: center-fed room recipe → centerfed_hash. NOT UE/Unity CQB panels — id+depth+pace seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'depth', 'pace'],
        properties: {
          id: {
            type: 'string',
            description: 'Center-fed room context id',
          },
          depth: {
            type: 'string',
            enum: ['shallow', 'mid', 'deep'],
            description: 'Room penetration depth',
          },
          pace: {
            type: 'string',
            enum: ['slow', 'flow', 'dynamic'],
            description: 'Clear pace',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'squeeze_latch',
      description:
        'SqueezeLatch: squeeze-point recipe → squeeze_hash. NOT UE/Unity CQB panels — id+width+pace seal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'width', 'pace'],
        properties: {
          id: {
            type: 'string',
            description: 'Squeeze context id',
          },
          width: {
            type: 'string',
            enum: ['tight', 'narrow', 'door'],
            description: 'Squeeze width',
          },
          pace: {
            type: 'string',
            enum: ['slow', 'flow', 'rush'],
            description: 'Crossing pace',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'usd_connect',
      description:
        'UsdConnect: USD→glTF seal/export/invoke/verify feeding GltfLatch. NOT Unity/UE USD import docks. Sibling of BlenderConnect/FbxConnect. op=seal|export|invoke|verify.',
      x_aether_tip:
        'Prefer usd_export one-shot. Or op=invoke with source=stub://hero or file://hero.usd.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          op: {
            type: 'string',
            enum: ['seal', 'export', 'invoke', 'verify'],
            default: 'seal',
          },
          id: { type: 'string', description: 'Binding id (seal)' },
          source: {
            type: 'string',
            description:
              'usd|usda|usdc|stub|pack (seal) or stub:// / pack:// / file://.usd|.usda|.usdc (export/invoke)',
          },
          mode: {
            type: 'string',
            enum: ['export', 'import', 'roundtrip'],
            default: 'export',
          },
          latch: { type: 'boolean', default: true },
          verify: { type: 'boolean', default: true },
          spawn: { type: 'boolean', default: true },
          mesh_hash: { type: 'string', description: 'Expected mesh_hash (verify)' },
          x: { type: 'number', default: 0 },
          y: { type: 'number', default: 0 },
          z: { type: 'number', default: 0 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'usd_export',
      description:
        'One-shot UsdConnect: stub/usd → glTF → GltfLatch + mesh/world hash verify. Beats Unity USD / UE USD Interchange docks.',
      x_aether_tip:
        'source=stub://hero or file://hero.usd. Defaults latch+verify. Fixture proves seal without USD libs.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['source'],
        properties: {
          source: { type: 'string' },
          latch: { type: 'boolean', default: true },
          verify: { type: 'boolean', default: true },
          spawn: { type: 'boolean', default: true },
          x: { type: 'number', default: 0 },
          y: { type: 'number', default: 0 },
          z: { type: 'number', default: 0 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'bounding_latch',
      description:
        'BoundingLatch: bounding-overwatch seal (id+role+distance → bounding_hash). NOT UE/Unity CQB panels.',
      x_aether_tip:
        'One-shot bounding_hash seal — beats UE/Unity CQB panels (agent_bounding_latch beats_all).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'role', 'distance'],
        properties: {
          id: { type: 'string', description: 'Bounding action id' },
          role: {
            type: 'string',
            enum: ['bound', 'cover', 'leapfrog'],
            description: 'Role bound|cover|leapfrog',
          },
          distance: {
            type: 'string',
            enum: ['short', 'mid', 'long'],
            description: 'Distance short|mid|long',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'serpentine_latch',
      description:
        'SerpentineLatch: serpentine path seal → serpentine_hash. NOT UE/Unity CQB panels — agent path without CQB UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: {
            type: 'string',
            description: 'Serpentine path context id (e.g. s1)',
          },
          turns: {
            type: 'string',
            enum: ['one', 'two', 'multi'],
            default: 'two',
            description: 'Turn count',
          },
          pace: {
            type: 'string',
            enum: ['slow', 'flow', 'rush'],
            default: 'flow',
            description: 'Path pace',
          },
        },
      },
    },
  },
    {
    type: 'function' as const,
    function: {
      name: 'cornerclear_latch',
      description:
        'CornerclearLatch: corner-clear seal → cornerclear_hash. NOT UE/Unity CQB panels — agent corner clear without CQB UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: {
            type: 'string',
            description: 'Cornerclear context id (e.g. c1)',
          },
          hand: {
            type: 'string',
            enum: ['left', 'right'],
            default: 'left',
            description: 'Corner hand',
          },
          depth: {
            type: 'string',
            enum: ['shallow', 'deep', 'blind'],
            default: 'shallow',
            description: 'Clear depth',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'highlow_latch',
      description:
        'HighlowLatch: high-low entry seal → highlow_hash. NOT UE/Unity CQB panels — agent high-low without CQB UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: {
            type: 'string',
            description: 'Highlow context id (e.g. h1)',
          },
          high: {
            type: 'string',
            enum: ['left', 'right'],
            default: 'left',
            description: 'High-side hand',
          },
          low: {
            type: 'string',
            enum: ['left', 'right'],
            default: 'right',
            description: 'Low-side hand',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'obj_connect',
      description:
        'ObjConnect: OBJ→glTF seal/export/invoke/verify feeding GltfLatch. NOT Unity/UE OBJ import docks. Sibling of BlenderConnect/FbxConnect. op=seal|export|invoke|verify.',
      x_aether_tip:
        'Prefer obj_export one-shot. Or op=invoke with source=stub://prop or file://prop.obj.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          op: {
            type: 'string',
            enum: ['seal', 'export', 'invoke', 'verify'],
            default: 'seal',
          },
          id: { type: 'string', description: 'Binding id (seal)' },
          source: {
            type: 'string',
            description:
              'obj|stub|pack (seal) or stub:// / pack:// / file://.obj (export/invoke)',
          },
          mode: {
            type: 'string',
            enum: ['export', 'import', 'roundtrip'],
            default: 'export',
          },
          latch: { type: 'boolean', default: true },
          verify: { type: 'boolean', default: true },
          spawn: { type: 'boolean', default: true },
          mesh_hash: { type: 'string', description: 'Expected mesh_hash (verify)' },
          x: { type: 'number', default: 0 },
          y: { type: 'number', default: 0 },
          z: { type: 'number', default: 0 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'obj_export',
      description:
        'One-shot ObjConnect: stub/obj → glTF → GltfLatch + mesh/world hash verify. Beats Unity OBJ / UE OBJ Interchange docks.',
      x_aether_tip:
        'source=stub://prop or file://prop.obj. Defaults latch+verify. Fixture proves seal without heavy converters.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['source'],
        properties: {
          source: { type: 'string' },
          latch: { type: 'boolean', default: true },
          verify: { type: 'boolean', default: true },
          spawn: { type: 'boolean', default: true },
          x: { type: 'number', default: 0 },
          y: { type: 'number', default: 0 },
          z: { type: 'number', default: 0 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'crossdeck_latch',
      description:
        'CrossdeckLatch: cross-deck seal → crossdeck_hash. NOT UE/Unity CQB panels — agent deck cross without CQB UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: {
            type: 'string',
            description: 'Cross-deck context id (e.g. x1)',
          },
          span: {
            type: 'string',
            enum: ['short', 'mid', 'long'],
            default: 'mid',
            description: 'Deck span',
          },
          pace: {
            type: 'string',
            enum: ['slow', 'flow', 'rush'],
            default: 'flow',
            description: 'Cross pace',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'quickpeek_latch',
      description:
        'QuickpeekLatch: quick-peek seal → quickpeek_hash. NOT UE/Unity CQB panels — agent id+side+duration seal.',
      x_aether_tip:
        'One-shot quick peek — id + side + duration; verify quickpeek_hash; keeps agent_ease.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'side', 'duration'],
        properties: {
          id: { type: 'string', description: 'Quickpeek id (e.g. q1)' },
          side: {
            type: 'string',
            enum: ['left', 'right', 'up'],
            description: 'Peek side',
          },
          duration: {
            type: 'string',
            enum: ['flash', 'short', 'hold'],
            description: 'Peek duration',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'narrowhall_latch',
      description:
        'NarrowhallLatch: narrow-hall seal → narrowhall_hash. NOT UE/Unity CQB panels — agent narrow hall without CQB UI.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: {
            type: 'string',
            description: 'Narrowhall context id (e.g. h1)',
          },
          width: {
            type: 'string',
            enum: ['tight', 'single', 'double'],
            default: 'tight',
            description: 'Hall width',
          },
          pace: {
            type: 'string',
            enum: ['crawl', 'walk', 'bound'],
            default: 'crawl',
            description: 'Move pace',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'stairwell_latch',
      description:
        'StairwellLatch: stairwell seal → stairwell_hash. NOT UE/Unity CQB panels.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: { type: 'string', description: 'StairwellLatch id (e.g. s1)' },
          direction: {
            type: 'string',
            enum: ['up', 'down', 'both'],
            default: 'up',
            description: 'direction',
          },
          cover: {
            type: 'string',
            enum: ['open', 'rail', 'solid'],
            default: 'rail',
            description: 'cover',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'vehicleclear_latch',
      description:
        'VehicleclearLatch: vehicle-clear seal → vehicleclear_hash. NOT UE/Unity CQB panels.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: { type: 'string', description: 'VehicleclearLatch id (e.g. v1)' },
          vehicle: {
            type: 'string',
            enum: ['car', 'van', 'bus', 'truck'],
            default: 'van',
            description: 'vehicle',
          },
          approach: {
            type: 'string',
            enum: ['near', 'far', 'rear'],
            default: 'near',
            description: 'approach',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'rooftop_latch',
      description:
        'RooftopLatch: rooftop seal → rooftop_hash. NOT UE/Unity CQB panels.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: { type: 'string', description: 'RooftopLatch id (e.g. r1)' },
          edge: {
            type: 'string',
            enum: ['parapet', 'open', 'skylight'],
            default: 'parapet',
            description: 'edge',
          },
          overwatch: {
            type: 'string',
            enum: ['hold', 'scan', 'bound'],
            default: 'hold',
            description: 'overwatch',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'basement_latch',
      description:
        'BasementLatch: basement seal → basement_hash. NOT UE/Unity CQB panels.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: { type: 'string', description: 'BasementLatch id (e.g. b1)' },
          layout: {
            type: 'string',
            enum: ['open', 'rooms', 'tunnel'],
            default: 'rooms',
            description: 'layout',
          },
          threat: {
            type: 'string',
            enum: ['clear', 'hold', 'hostile'],
            default: 'clear',
            description: 'threat',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'attic_latch',
      description:
        'AtticLatch: attic seal → attic_hash. NOT UE/Unity CQB panels.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: { type: 'string', description: 'AtticLatch id (e.g. a1)' },
          access: {
            type: 'string',
            enum: ['hatch', 'stair', 'ladder'],
            default: 'hatch',
            description: 'access',
          },
          light: {
            type: 'string',
            enum: ['dark', 'dim', 'day'],
            default: 'dark',
            description: 'light',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'courtyard_latch',
      description:
        'CourtyardLatch: courtyard seal → courtyard_hash. NOT UE/Unity CQB panels.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: { type: 'string', description: 'CourtyardLatch id (e.g. c1)' },
          shape: {
            type: 'string',
            enum: ['square', 'l', 'u'],
            default: 'l',
            description: 'shape',
          },
          overwatch: {
            type: 'string',
            enum: ['roof', 'window', 'none'],
            default: 'roof',
            description: 'overwatch',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'alley_latch',
      description:
        'AlleyLatch: alley seal → alley_hash. NOT UE/Unity CQB panels.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: {
          id: { type: 'string', description: 'AlleyLatch id (e.g. a1)' },
          length: {
            type: 'string',
            enum: ['short', 'mid', 'long'],
            default: 'mid',
            description: 'length',
          },
          cover: {
            type: 'string',
            enum: ['dumpster', 'door', 'open'],
            default: 'dumpster',
            description: 'cover',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'hangar_latch',
      description:
        'HangarLatch: one-shot hangar-bay seal → hangar_hash. NOT UE/Unity CQB panels. 3 fields, 1 step.',
      x_aether_tip:
        'One call: id + bay + door. Read schema_tokens (chars/4) and hangar_hash. Keeps steps_to_playable.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'bay', 'door'],
        properties: {
          id: { type: 'string', description: 'Hangar id (e.g. h1)' },
          bay: {
            type: 'string',
            enum: ['one', 'two', 'row'],
            description: 'Bay count',
          },
          door: {
            type: 'string',
            enum: ['shut', 'ajar', 'open'],
            description: 'Bay door',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'jetway_latch',
      description:
        'JetwayLatch: one-shot jet-bridge seal → jetway_hash. NOT UE/Unity spline panels. 3 fields, 1 step.',
      x_aether_tip:
        'One call: id + span + lip. Read schema_tokens (chars/4) and jetway_hash. Replaces a multi-tool bridge loop.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'span', 'lip'],
        properties: {
          id: { type: 'string', description: 'Jetway id (e.g. j1)' },
          span: {
            type: 'string',
            enum: ['short', 'long', 'flex'],
            description: 'Bridge span',
          },
          lip: {
            type: 'string',
            enum: ['stowed', 'docked'],
            description: 'Bridge lip',
          },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'collect_latch',
      description:
        'CollectLatch: one-shot pickup win. Spawns `need` tagged pickups and sets playable.won when the player overlaps them. NOT a Unity trigger + score script + UI loop.',
      x_aether_tip: 'One call: id + tag + need (1..8). Walk the player into a pickup via sim_step.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'tag', 'need'],
        properties: {
          id: { type: 'string', description: 'Rule id (e.g. c1)' },
          tag: { type: 'string', description: 'Pickup tag (e.g. orb)' },
          need: { type: 'integer', minimum: 1, maximum: 8, description: 'How many to collect' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'life_latch',
      description:
        'LifeLatch: one-shot health and hazard fail. Spawns a hurt volume and sets playable.lost when the player overlaps it at 0 hp. NOT a health component + damage UI loop.',
      x_aether_tip: 'One call: id + hp (1..20) + hurt tag. sim_step drains 1 hp per overlap.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'hp', 'hurt'],
        properties: {
          id: { type: 'string', description: 'Rule id (e.g. p1)' },
          hp: { type: 'integer', minimum: 1, maximum: 20 },
          hurt: { type: 'string', description: 'Hazard tag (e.g. hazard)' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'score_latch',
      description:
        'ScoreLatch: add points toward a goal in one call. Sets playable.won at the goal. NOT a score manager + event + HUD.',
      x_aether_tip: 'One call: id + goal + add. Repeat to add more. Won when points >= goal.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'goal'],
        properties: {
          id: { type: 'string' },
          goal: { type: 'integer', minimum: 1, maximum: 999 },
          add: { type: 'integer', minimum: 0, maximum: 999, default: 0 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'timer_latch',
      description:
        'TimerLatch: one-shot countdown. sim_step drains it and sets playable.timeup at zero. NOT a timer script + HUD + game mode.',
      x_aether_tip: 'One call: id + secs (1..180).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'secs'],
        properties: {
          id: { type: 'string' },
          secs: { type: 'integer', minimum: 1, maximum: 180 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'publish_latch',
      description:
        'PublishLatch: one-shot pack of the current playable (world_hash + name). NOT a player build, content cook, or upload. Not SparkPath (that boots from a prompt).',
      x_aether_tip: 'One call: id + name. Read publish_hash and package.world_hash.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'name'],
        properties: {
          id: { type: 'string' },
          name: { type: 'string', description: 'Package name, no spaces (e.g. orb_rush)' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'fold_schema',
      description:
        'FoldLatch: one schema in context boots a playable world. Inner load/camera/observe stay in-process. NOT an MCP tool catalog.',
      x_aether_tip: 'One call: {g:"neon yard"}. Read schema_tokens (chars/4). Replaces loading a tool catalog before play.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: {
          g: { type: 'string', description: 'Short goal, e.g. neon yard' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'loop_latch',
      description:
        'LoopLatch: one call seals a playable loop (verb, win, fail) and spawns the pawn plus win target. NOT an editor game-mode.',
      x_aether_tip: 'One call: {v:"move", w:"orb", f:"void"}. Read schema_tokens (chars/4) and loop_hash.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['v', 'w', 'f'],
        properties: {
          v: { type: 'string', enum: ['move', 'jump', 'shoot'], description: 'Player verb' },
          w: { type: 'string', enum: ['orb', 'goal', 'time'], description: 'Win kind' },
          f: { type: 'string', enum: ['void', 'hit', 'time'], description: 'Fail kind' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'respawn_latch',
      description:
        'RespawnLatch: one-shot lives and a spawn at the origin. sim_step returns the player until lives run out, then sets playable.lost. NOT a spawn point + lives HUD.',
      x_aether_tip: 'One call: id + lives (1..9).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'lives'],
        properties: {
          id: { type: 'string' },
          lives: { type: 'integer', minimum: 1, maximum: 9 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'arena_latch',
      description:
        'ArenaLatch: one-shot out-of-bounds fail. sim_step sets playable.lost when the player leaves the radius from the origin. NOT a bounds volume + kill script + HUD.',
      x_aether_tip: 'One call: id + radius (4..64).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'radius'],
        properties: {
          id: { type: 'string' },
          radius: { type: 'integer', minimum: 4, maximum: 64 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'checkpoint_latch',
      description:
        'CheckpointLatch: one-shot place the player at x,z. Spawns the player if missing. NOT a checkpoint prefab + trigger + restore script.',
      x_aether_tip: 'One call: id + x + z, each -64..64.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'integer', minimum: -64, maximum: 64 },
          z: { type: 'integer', minimum: -64, maximum: 64 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'see_act',
      description:
        'One observe→act round. The digest stays inside the call. Reply is {w,h}. a=go possess-drives to the goal.',
      x_aether_tip: 'Prefer over observe then a second tool. Schema is {a:"go"}.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: { a: { type: 'string', enum: ['go'], default: 'go' } },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'plan_act',
      description:
        'Plan a goal, run the first act, return {a,ok} only (≤12 tokens). Not a multi-tool dump.',
      x_aether_tip: 'g is the goal, e.g. "neon yard". The act result stays inside the call.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: { g: { type: 'string', description: 'Goal, e.g. neon yard' } },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'ship_act',
      description:
        'Pack a playable and return the first observe as {s,n} only (≤10 tokens). Not a pack+inspect dump.',
      x_aether_tip: 'g is the goal, default aaa. The pack result stays inside the call.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: { g: { type: 'string', description: 'Goal, default aaa' } },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'build_round',
      description:
        'Goal → compose → play → observe card {s,n} only (≤12 tokens). Not Godot editor panels.',
      x_aether_tip: 'g is yard, arena, vault, or a compose prompt. Panel dumps stay inside the call.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: { g: { type: 'string', description: 'Goal, default yard' } },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'play_loop',
      description:
        'Evidence play loop in one call. Receipt is {w} only. play_loop_tokens is schema plus receipt (≤12).',
      x_aether_tip: 'g is win. Possess, drive, check, and the command log stay inside.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        properties: { g: { type: 'string', description: 'Goal, default win' } },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'key_latch',
      description:
        'KeyLatch: one-shot open a tagged gate. Removes every entity with that tag. NOT a lock prefab + key pickup + door script.',
      x_aether_tip: 'Spawn the gate first, then one call: id + gate tag (not "player").',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'gate'],
        properties: {
          id: { type: 'string' },
          gate: { type: 'string', description: 'Tag on the closed gate (e.g. door)' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'reach_latch',
      description:
        'ReachLatch: one-shot reach-point win. NOT a goal prefab + trigger + objective HUD. NOT AAA MarkLatch.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z', 'r'],
        properties: {
          id: { type: 'string' },
          x: { type: 'integer' },
          z: { type: 'integer' },
          r: { type: 'integer' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'switch_latch',
      description:
        'SwitchLatch: one-shot toggle. Raises tagged props to y=3, and the next call lowers them to y=0. NOT a lamp prefab + toggle script + HUD.',
      x_aether_tip: 'Spawn the prop first. One call: id + tag (not "player").',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'tag'],
        properties: {
          id: { type: 'string' },
          tag: { type: 'string', description: 'Prop tag (e.g. lamp)' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'hold_latch',
      description:
        'HoldLatch: stay inside a radius of the origin for secs to win. Leaving resets the timer. NOT a zone prefab + timer script + HUD.',
      x_aether_tip: 'One call: id + r (1..32) + secs (1..30). Needs a player inside the disk.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'r', 'secs'],
        properties: {
          id: { type: 'string' },
          r: { type: 'integer', minimum: 1, maximum: 32 },
          secs: { type: 'integer', minimum: 1, maximum: 30 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'swap_latch',
      description:
        'SwapLatch: exchange the player and the first entity with this tag on xz. NOT a decoy prefab + swap script + bind.',
      x_aether_tip: 'Spawn the decoy and the player first. One call: id + tag (not "player").',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'tag'],
        properties: {
          id: { type: 'string' },
          tag: { type: 'string', description: 'Decoy tag (e.g. decoy)' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'stamina_latch',
      description:
        'StaminaLatch: stock N seconds of character move. Holding a move key spends it; at zero the pawn stays put until the key is released, then it regens. NOT a stamina component + drain + regen.',
      x_aether_tip: 'One call: id + n (1..9). Then set_control_mode character, inject_key, sim_step.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'n'],
        properties: {
          id: { type: 'string' },
          n: { type: 'integer', minimum: 1, maximum: 9 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'grow_latch',
      description:
        'GrowLatch: the first entity with this tag grows to scale 2 on sim_step, then gains tag ripe and playable.ripe. NOT a grow script + stage + harvest.',
      x_aether_tip: 'Spawn the crop first. One call: id + tag (not "player").',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'tag'],
        properties: {
          id: { type: 'string' },
          tag: { type: 'string', description: 'Crop tag (e.g. crop)' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'hook_latch',
      description:
        'HookLatch: each sim_step pulls the player toward x,z at 8 units/sec and stops on arrival (playable.hooked). NOT a grapple script + pull + aim.',
      x_aether_tip: 'Spawn the player first. One call: id + x + z, each axis -64..64.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'mine_latch',
      description:
        'MineLatch: remove the first entity with this tag and set playable.mined to that tag. NOT an ore prefab + extract script + bag.',
      x_aether_tip: 'Spawn the ore first. One call: id + tag (not "player").',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'tag'],
        properties: {
          id: { type: 'string' },
          tag: { type: 'string', description: 'Ore tag (e.g. ore)' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'ride_latch',
      description:
        'RideLatch: put the player on the first entity with this tag. The same call again steps off 1.5 units. While mounted, sim_step keeps the seat. NOT a mount script + dismount + ride anim.',
      x_aether_tip: 'Spawn the mount and the player first. One call: id + tag (not "player"). Call again to dismount.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'tag'],
        properties: {
          id: { type: 'string' },
          tag: { type: 'string', description: 'Mount tag (e.g. horse)' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'toss_latch',
      description:
        'TossLatch: each sim_step carries the first entity tagged toss toward x,z at 8 units/sec and sets playable.tossed on arrival. NOT a throw script + aim + arc.',
      x_aether_tip: 'Spawn a prop tagged toss first. One call: id + x + z, each axis -64..64.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'dig_latch',
      description:
        'DigLatch: open a hole at x,z (y=-1) and set playable.dug. NOT a dig script + hole mesh + nav dirty.',
      x_aether_tip: 'One call: id + x + z, each axis -64..64.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'make_latch',
      description:
        'MakeLatch: craft recipe "ax" by spending one entity tagged ore, then spawn the ax and set playable.crafted. craft_latch remains the hash seal. NOT a recipe asset + station + cost UI.',
      x_aether_tip: 'Spawn an ore first. One call: id + recipe "ax".',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'recipe'],
        properties: {
          id: { type: 'string' },
          recipe: { type: 'string', description: 'Recipe id. "ax" spends one ore.' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'lockpick_latch',
      description:
        'LockpickLatch: while the player stays within 2 units of the first entity tagged lock, sim_step fills N seconds. Leaving pauses. At N the lock gains tag open and playable.unlocked. NOT a lock prefab + pick script + pin UI.',
      x_aether_tip: 'Spawn a lock and the player first. One call: id + n (1..9).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'n'],
        properties: {
          id: { type: 'string' },
          n: { type: 'integer', minimum: 1, maximum: 9 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'fish_latch',
      description:
        'FishLatch: while the player stays within 2 units of the first entity tagged water, sim_step fills N seconds. Leaving resets the timer. At N the water gains tag caught and playable.caught. NOT a rod + bobber + bite UI.',
      x_aether_tip: 'Spawn water and the player first. One call: id + n (1..9).',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'n'],
        properties: {
          id: { type: 'string' },
          n: { type: 'integer', minimum: 1, maximum: 9 },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'chop_latch',
      description:
        'ChopLatch: remove the first entity with this tag and leave a stump at its xz. Sets playable.chopped. NOT a tree prefab + chop script + stump.',
      x_aether_tip: 'Spawn the tree first. One call: id + tag (not "player").',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'tag'],
        properties: {
          id: { type: 'string' },
          tag: { type: 'string', description: 'Tree tag (e.g. tree)' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'water_latch',
      description:
        'WaterLatch: fill from the first entity tagged water and set playable.filled. NOT a well + fill script + bottle.',
      x_aether_tip: 'Spawn water first. One call: id.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id'],
        properties: { id: { type: 'string' } },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'sleep_latch',
      description:
        'SleepLatch: rest n seconds (1..9). sim_step counts it down, then sets playable.rested. NOT a bed + sleep script + fade.',
      x_aether_tip: 'One call: n. Then sim_step until the rest ends.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['n'],
        properties: { n: { type: 'integer', minimum: 1, maximum: 9 } },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'wall_latch',
      description:
        'WallLatch: place a wall at x,z (y=1) and set playable.built. build_latch stays the modular place seal. NOT a wall prefab + snap + nav block.',
      x_aether_tip: 'One call: id + x + z, each axis -64..64.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'repair_latch',
      description:
        'RepairLatch: restore the first entity with this tag to scale 1, add tag repaired, and set playable.repaired. NOT a repair script + mesh + cost.',
      x_aether_tip: 'Spawn the broken prop first. One call: id + tag (not "player").',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'tag'],
        properties: {
          id: { type: 'string' },
          tag: { type: 'string', description: 'Prop tag (e.g. wall)' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'barter_latch',
      description:
        'BarterLatch: remove the first entity tagged give and spawn take in its place. Sets playable.traded. trade_latch stays the economy seal. NOT a give script + take script + trade UI.',
      x_aether_tip: 'Spawn the give item first. One call: id + give + take. One-letter names are 8 tokens; three string fields cannot fit in 6.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'give', 'take'],
        properties: {
          id: { type: 'string' },
          give: { type: 'string' },
          take: { type: 'string' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'fence_latch',
      description:
        'FenceLatch: place two fence posts at x,z and x+2 (y=0.5) and set playable.fenced. NOT a fence prefab + snap + link.',
      x_aether_tip: 'One call: id + x + z, each axis -64..64.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'bridge_latch',
      description:
        'BridgeLatch: place a span from x,z to x+4 (y=0.5) and set playable.bridged. NOT a bridge prefab + deck + nav.',
      x_aether_tip: 'One call: id + x + z. x must sit in -64..60 so the far end stays in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'door_latch',
      description:
        'DoorLatch: place a shut gate at x,z (y=1). The same xz opens it (y=0, tag open). gate_latch stays the progress seal. NOT a gate prefab + hinge + open script.',
      x_aether_tip: 'One schema: id + x + z, each axis -64..64. Call twice at the same xz to open.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'ladder_latch',
      description:
        'LadderLatch: place a climb ladder at x,z from y=0 to y=3 and set playable.laddered. climb_latch stays the mantle seal. NOT a ladder prefab + climb + snap.',
      x_aether_tip: 'One call: id + x + z, each axis -64..64.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'ramp_latch',
      description:
        'RampLatch: place a slope from x,z (y=0) up to x+2 (y=1) and set playable.ramped. NOT a ramp prefab + slope + nav.',
      x_aether_tip: 'One call: id + x + z. x must sit in -64..62 so the high end stays in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'roof_latch',
      description:
        'RoofLatch: place a roof slab at y=3 covering x..x+2 and z..z+2, and set playable.roofed. NOT a roof prefab + cover + snap.',
      x_aether_tip: 'One call: id + x + z. Both axes must sit in -64..62 so the far corners stay in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'pillar_latch',
      description:
        'PillarLatch: place a column at x,z from y=0 to y=4 and set playable.pillared. NOT a pillar prefab + shaft + cap.',
      x_aether_tip: 'One call: id + x + z, each axis -64..64.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'floor_latch',
      description:
        'FloorLatch: place a 1x1 floor tile at y=0 covering x..x+1 and z..z+1, and set playable.floored. NOT a floor prefab + grid + snap.',
      x_aether_tip: 'One call: id + x + z. Both axes must sit in -64..63 so the far corners stay in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'rail_latch',
      description:
        'RailLatch: place a handrail at y=1.5 from x,z to x+2 and set playable.railed. NOT a rail prefab + post + hand.',
      x_aether_tip: 'One call: id + x + z. x must sit in -64..62 so the far end stays in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'bench_latch',
      description:
        'BenchLatch: place a seat at x,z (y=0.5) with a back at y=1 and set playable.seated. NOT a bench prefab + sit + snap.',
      x_aether_tip: 'One call: id + x + z, each axis -64..64.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'crate_latch',
      description:
        'CrateLatch: place a unit crate centered at x,z,y=0.5 and set playable.crated. NOT a crate prefab + physics + snap.',
      x_aether_tip: 'One call: id + x + z, each axis -64..64.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'lamp_latch',
      description:
        'LampLatch: place a lamp at x,z with the post at y=0 and the head at y=2.5, and set playable.lit. NOT a lamp prefab + light + snap.',
      x_aether_tip: 'One call: id + x + z, each axis -64..64.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'chest_latch',
      description:
        'ChestLatch: place a storage chest at x,z (base y=0.25, lid y=0.5) and set playable.stored. NOT a chest prefab + lid + store script.',
      x_aether_tip: 'One call: id + x + z, each axis -64..64.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'shelf_latch',
      description:
        'ShelfLatch: place a shelf board at y=1.25 from x,z to x+1 and set playable.shelved. NOT a shelf prefab + snap + slot.',
      x_aether_tip: 'One call: id + x + z. x must sit in -64..63 so the far end stays in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'sign_latch',
      description:
        'SignLatch: place a sign at x,z (post y=0, board y=2) and set playable.signed. NOT a sign prefab + text + snap.',
      x_aether_tip: 'One call: id + x + z, each axis -64..64.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'table_latch',
      description:
        'TableLatch: place a 1x1 tabletop at y=0.75 covering x..x+1 and z..z+1, and set playable.tabled. NOT a table prefab + legs + snap.',
      x_aether_tip: 'One call: id + x + z. Both axes must sit in -64..63 so the far corners stay in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'chair_latch',
      description:
        'ChairLatch: place a seat at x,z (y=0.5) and a back half a unit behind it (y=1) and set playable.chaired. NOT a chair prefab + back + snap.',
      x_aether_tip: 'One call: id + x + z. z must sit in -64..63.5 so the back stays in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'bed_latch',
      description:
        'BedLatch: place a raised head at x,z (y=0.5) and a lower foot at x+2 (y=0.25), and set playable.bedded. NOT a bed prefab + headboard + snap.',
      x_aether_tip: 'One call: id + x + z. x must sit in -64..62 so the foot stays in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'desk_latch',
      description:
        'DeskLatch: place a 2-unit work surface at y=0.75 from x,z to x+2 and set playable.desked. NOT a desk prefab + hutch + snap.',
      x_aether_tip: 'One call: id + x + z. x must sit in -64..62 so the far end stays in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'couch_latch',
      description:
        'CouchLatch: place two seats at y=0.5 from x to x+2 and a back behind the middle, and set playable.couched. NOT a couch prefab + back + snap.',
      x_aether_tip: 'One call: id + x + z. x must sit in -64..62 and z in -64..63.5.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'worktop_latch',
      description:
        'WorktopLatch: place an L-shaped counter at y=1 (run to x+1.5, return to z+1) and set playable.countered. counter_latch stays the riposte seal. NOT a counter prefab + run + snap.',
      x_aether_tip: 'One call: id + x + z. x must sit in -64..62.5 and z in -64..63.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'cabinet_latch',
      description:
        'CabinetLatch: place three shelves at y=0, y=1, and y=2 on the same x,z, and set playable.cabineted. NOT a cabinet prefab + door + snap.',
      x_aether_tip: 'One call: id + x + z, each axis -64..64.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'sink_latch',
      description:
        'SinkLatch: place a rim at y=1 and a bowl at y=0.75 on the same x,z, and set playable.sinked. NOT a sink prefab + tap + plumbing.',
      x_aether_tip: 'One call: id + x + z, each axis -64..64.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'fridge_latch',
      description:
        'FridgeLatch: place a base at y=0, a freezer split at y=1.25, and a top at y=1.75, and set playable.fridged. NOT a fridge prefab + door + cooler.',
      x_aether_tip: 'One call: id + x + z, each axis -64..64.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'oven_latch',
      description:
        'OvenLatch: place a box at y=0.5 and a vent at y=1.5 on the same x,z, and set playable.heated. NOT an oven prefab + rack + heat.',
      x_aether_tip: 'One call: id + x + z, each axis -64..64.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'toilet_latch',
      description:
        'ToiletLatch: place a seat at y=0.5 and a tank half a unit behind it at y=0.75, and set playable.flushed. NOT a toilet prefab + tank + flush.',
      x_aether_tip: 'One call: id + x + z. z must sit in -64..63.5 so the tank stays in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'shower_latch',
      description:
        'ShowerLatch: place a tray at y=0.125 spanning 1 and a head at y=2.25, and set playable.rinsed. NOT a shower prefab + head + spray.',
      x_aether_tip: 'One call: id + x + z. x must sit in -64..63 so the far tray corner stays in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'washer_latch',
      description:
        'WasherLatch: place a body at y=0.375 and a porthole half a unit forward at y=0.625, and set playable.washed. NOT a washer prefab + drum + spin.',
      x_aether_tip: 'One call: id + x + z. z must sit in -64..63.5 so the porthole stays in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'bathtub_latch',
      description:
        'BathtubLatch: place rims at y=0.625 spanning 1.5 and a drain at the midpoint y=0.125, and set playable.bathed. NOT a tub prefab + drain + fill.',
      x_aether_tip: 'One call: id + x + z. x must sit in -64..62.5 so the far rim stays in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'dryer_latch',
      description:
        'DryerLatch: place a body at y=0.5 and a side exhaust at y=1.125, and set playable.tumbled. NOT a dryer prefab + vent + tumble.',
      x_aether_tip: 'One call: id + x + z. x must sit in -64..63.5 so the exhaust stays in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'dresser_latch',
      description:
        'DresserLatch: place drawer fronts at y=0.25, y=0.625, and y=1, and set playable.folded. NOT a dresser prefab + pulls + fold.',
      x_aether_tip: 'One call: id + x + z, each axis -64..64.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'rug_latch',
      description:
        'RugLatch: place a 1x1 pile at y=0.125 and set playable.spread. NOT a rug prefab + edge + lay.',
      x_aether_tip: 'One call: id + x + z. x and z must sit in -64..63 so the far corners stay in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'nightstand_latch',
      description:
        'NightstandLatch: place a top at y=0.625 and one drawer at y=0.375, and set playable.bedside. NOT a stand prefab + drawer + lamp.',
      x_aether_tip: 'One call: id + x + z, each axis -64..64.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'wardrobe_latch',
      description:
        'WardrobeLatch: place two doors at y=1 spanning 0.75 and a rail at y=1.75, and set playable.hung. NOT a wardrobe prefab + door + rail.',
      x_aether_tip: 'One call: id + x + z. x must sit in -64..63.25 so the right door stays in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'curtain_latch',
      description:
        'CurtainLatch: place a rod at y=2.25 spanning 1.5 and a hem at the midpoint y=0.25, and set playable.drawn. NOT a curtain prefab + drape + hem.',
      x_aether_tip: 'One call: id + x + z. x must sit in -64..62.5 so the far rod end stays in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'painting_latch',
      description:
        'PaintingLatch: place a 0.5×0.5 canvas with its bottom edge at y=1.5, and set playable.framed. NOT a painting prefab + canvas + hang.',
      x_aether_tip: 'One call: id + x + z. x must sit in -64..63.5 so the right edge stays in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'vo_latch',
      description:
        'VoLatch: one-shot seal a recorded VO clip to timed visemes (AA:0,PP:400). NOT MetaHuman Audio2Face, Sequencer, or Waveform lip panels.',
      x_aether_tip: 'id + clip id + ms + viseme marks. LineLatch still binds text; this seals the take.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'clip', 'ms', 'visemes'],
        properties: {
          id: { type: 'string' },
          clip: { type: 'string', description: 'Recorded clip id (ascii, no path)' },
          ms: { type: 'integer', minimum: 40, maximum: 60000 },
          visemes: { type: 'string', description: 'CODE:ms pairs, strictly increasing, last < ms' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'clock_latch',
      description:
        'ClockLatch: place a face at y=1.75 and a pendulum at y=1.25, and set playable.chimed. NOT a clock prefab + hands + chime.',
      x_aether_tip: 'One call: id + x + z, each axis -64..64.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'fireplace_latch',
      description:
        'FireplaceLatch: place a hearth at y=0.125 spanning 1.5 and a mantel at y=1.25, and set playable.kindled. NOT a hearth prefab + mantel + fire.',
      x_aether_tip: 'One call: id + x + z. x must sit in -64..62.5 so the far hearth end stays in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'vase_latch',
      description:
        'VaseLatch: place a base at y=0.125 and a lip at y=0.75, and set playable.arranged. NOT a vase prefab + lip + stem.',
      x_aether_tip: 'One call: id + x + z, each axis -64..64.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'hamper_latch',
      description:
        'HamperLatch: place a rim at y=0.5 spanning 0.5 and a floor at the midpoint y=0.125, and set playable.heaped. NOT a hamper prefab + rim + load.',
      x_aether_tip: 'One call: id + x + z. x must sit in -64..63.5 so the far rim stays in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'pillow_latch',
      description:
        'PillowLatch: place a pad at y=0.375 spanning 0.5, and set playable.fluffed. NOT a pillow prefab + case + fluff.',
      x_aether_tip: 'One call: id + x + z. x must sit in -64..63.5 so the far end stays in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'blanket_latch',
      description:
        'BlanketLatch: place a 1x1 cloth at y=0.25 and set playable.tucked. NOT a blanket prefab + hem + tuck.',
      x_aether_tip: 'One call: id + x + z. x and z must sit in -64..63 so the far corners stay in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'window_latch',
      description:
        'WindowLatch: place a 1x1 pane with its sill at y=1, and set playable.glazed. NOT a window prefab + sill + glass.',
      x_aether_tip: 'One call: id + x + z. x must sit in -64..63 so the far jamb stays in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'towel_latch',
      description:
        'TowelLatch: place a rod at y=1.5 spanning 0.5 and a hem at the midpoint y=0.75, and set playable.dried. NOT a towel prefab + hem + dry.',
      x_aether_tip: 'One call: id + x + z. x must sit in -64..63.5 so the far end stays in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'basket_latch',
      description:
        'BasketLatch: place a rim at y=0.375 spanning 0.75 and a floor at the midpoint y=0.125, and set playable.gathered. NOT a basket prefab + weave + fill.',
      x_aether_tip: 'One call: id + x + z. x must sit in -64..63.25 so the far rim stays in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'candle_latch',
      description:
        'CandleLatch: place a stick at y=0 and a flame at y=0.375, and set playable.waxed. NOT a candle prefab + flame + wax.',
      x_aether_tip: 'One call: id + x + z, each axis -64..64.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'book_latch',
      description:
        'BookLatch: place a closed book at y=1 spanning 0.25, and set playable.read. NOT a book prefab + pages + read.',
      x_aether_tip: 'One call: id + x + z. x must sit in -64..63.75 so the far edge stays in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'cup_latch',
      description:
        'CupLatch: place a bowl at y=0.125 and a handle a quarter unit aside at y=0.25, and set playable.sipped. NOT a cup prefab + handle + fill.',
      x_aether_tip: 'One call: id + x + z. x must sit in -64..63.75 so the handle stays in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'plate_latch',
      description:
        'PlateLatch: place a 0.5×0.5 dish at y=0.125 and set playable.served. NOT a plate prefab + rim + set.',
      x_aether_tip: 'One call: id + x + z. x and z must sit in -64..63.5 so the far rim stays in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'kettle_latch',
      description:
        'KettleLatch: place a body at y=0.25, a spout a quarter unit aside at y=0.375, and a lid at y=0.5, and set playable.boiled. NOT a kettle prefab + spout + boil.',
      x_aether_tip: 'One call: id + x + z. x must sit in -64..63.75 so the spout stays in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'bowl_latch',
      description:
        'BowlLatch: place a rim at y=0.25 spanning 0.5 and a center dip at y=0.125, and set playable.scooped. NOT a bowl prefab + dip + fill.',
      x_aether_tip: 'One call: id + x + z. x must sit in -64..63.5 so the far rim stays in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'pan_latch',
      description:
        'PanLatch: place a skillet at y=0.25 and a long handle at y=0.375, and set playable.seared. NOT a pan prefab + handle + heat.',
      x_aether_tip: 'One call: id + x + z. x must sit in -64..63.25 so the handle stays in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'pot_latch',
      description:
        'PotLatch: place a base at y=0.125, a rim at y=0.5, and a side lug at y=0.375, and set playable.stewed. NOT a pot prefab + lug + stew.',
      x_aether_tip: 'One call: id + x + z. x must sit in -64..63.75 so the lug stays in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'pitcher_latch',
      description:
        'PitcherLatch: place a body at y=0.375, a spout ahead at y=0.5, and a handle behind at y=0.5, and set playable.poured. NOT a pitcher prefab + spout + pour.',
      x_aether_tip: 'One call: id + x + z. x must sit in -63.75..63.5 so the spout and handle stay in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'tray_latch',
      description:
        'TrayLatch: place a 1×0.5 serving tray at y=0.25 and set playable.carried. NOT a tray prefab + lip + carry.',
      x_aether_tip: 'One call: id + x + z. x must sit in -64..63 and z in -64..63.5 so the far corners stay in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'coaster_latch',
      description:
        'CoasterLatch: place a 0.25×0.25 pad at y=0.375 and set playable.padded. NOT a coaster prefab + pad + set.',
      x_aether_tip: 'One call: id + x + z. x and z must sit in -64..63.75 so the far corners stay in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'napkin_latch',
      description:
        'NapkinLatch: place a folded 0.5×0.5 cloth at y=0.5 and set playable.laid. NOT a napkin prefab + fold + lay.',
      x_aether_tip: 'One call: id + x + z. x and z must sit in -64..63.5 so the far corners stay in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'glass_latch',
      description:
        'GlassLatch: place a foot at y=0.125, a stem at y=0.5, and a rim at y=1, and set playable.clinked. NOT a glass prefab + stem + rim.',
      x_aether_tip: 'One call: id + x + z. x and z must sit in -64..64.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'fork_latch',
      description:
        'ForkLatch: place a handle at y=0.125 and two tines at y=0.25, and set playable.tined. NOT a fork prefab + tine + set.',
      x_aether_tip: 'One call: id + x + z. x must sit in -64..63.25 and z in -64..63.875 so the tines stay in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'spoon_latch',
      description:
        'SpoonLatch: place a bowl at y=0.125 and a rising handle to y=0.5, and set playable.stirred. NOT a spoon prefab + bowl + stir.',
      x_aether_tip: 'One call: id + x + z. x must sit in -64..63.25 and z in -64..64 so the handle tip stays in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'ladle_latch',
      description:
        'LadleLatch: place a cup at y=0.375 and a grip at y=1.25, and set playable.ladled. NOT a ladle prefab + cup + dip.',
      x_aether_tip: 'One call: id + x + z. x must sit in -64..62.75 and z in -64..64 so the grip stays in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'knife_latch',
      description:
        'KnifeLatch: place a handle at y=0.25 and a blade tip at y=0.125, and set playable.pared. NOT a knife prefab + blade + cut.',
      x_aether_tip: 'One call: id + x + z. x must sit in -64..63 and z in -64..64 so the blade tip stays in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'saucer_latch',
      description:
        'SaucerLatch: place a 0.75 rim at y=0.25 and a well at y=0.125, and set playable.welled. NOT a saucer prefab + well + rest.',
      x_aether_tip: 'One call: id + x + z. x and z must sit in -64..63.25 so the far rim stays in range.',
      parameters: {
        type: 'object',
        additionalProperties: false,
        required: ['id', 'x', 'z'],
        properties: {
          id: { type: 'string' },
          x: { type: 'number' },
          z: { type: 'number' },
        },
      },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'cover_on',
      description: 'CoverOn: no args. Seals full cover and replies true.',
      x_aether_tip: 'Omit args.',
      parameters: { type: 'object', additionalProperties: false, properties: {} },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'rank_on',
      description: 'RankOn: no args. Seals rank 1 and replies true.',
      x_aether_tip: 'Omit args.',
      parameters: { type: 'object', additionalProperties: false, properties: {} },
    },
  },
  {
    type: 'function' as const,
    function: {
      name: 'weather_on',
      description: 'WeatherOn: no args. Seals a clear day and replies true.',
      x_aether_tip: 'Omit args.',
      parameters: { type: 'object', additionalProperties: false, properties: {} },
    },
  },
] as const

export type ToolName = (typeof AGENT_TOOLS)[number]['function']['name']

export type AgentEnvelope =
  | { id?: string | number; tool: ToolName; args?: Record<string, unknown> }
  | { id?: string | number; name: ToolName; arguments?: Record<string, unknown> | string }

export type AgentResult = {
  ok: boolean
  tool: string
  id?: string | number
  data?: unknown
  error?: string
  ms: number
}
