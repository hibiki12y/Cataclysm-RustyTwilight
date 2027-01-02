//! The rule wave of every package of the port. A rule that changes a game asks
//! `world.in_wave(gates::ITS_PACKAGE)`, so its author needs no number.
//!
//! A package that no release has yet stands at [`OPEN`]. A release writes the
//! number of its wave for the packages in it and raises [`OPEN`] for the rest.
//! Only the release does that. A number that was released never changes.
//!
//! One line for each package, because Git keeps the lines of both branches in
//! this file. The comment names its items in `todo.md`.

// Whoever raises OPEN names the last commit of the release before it, whose
// saves crates/scripts/upgrade-history.sh opens with the new client.
// Release 0.210.0 ended at a1e60dc856c31b5abaf6ea331820ebaecf8e172e.
// Release 0.211.0 ended at b617d59e90466b6b35bb99e458eb2715a3f3e26b.
// Release 0.212.0 ended at 650b0d121451304d51902f7507d22348c685c3ef.
// Release 0.213.0 ended at bcd1ab9439ca2d3a59a59f481226f3c8b2daa18e.
// Release 0.214.0 ended at 85a329d65010578c47af3bd5b57de713cbf655b6.
// Release 0.215.0 ended at f2372f9df381776b193c25f25f4400452d001a88.
// Release 0.216.0 ended at 02e60bd9c9d9b8961d0172c2a152963083d054e7.
// Release 0.217.0 ended at e6cbdc7ed3cb4f6664b9263d4b0e24055688c484.
// Release 0.218.0 ended at 5e04b07324404a2256b801d10832a5c4eeb05034.
// Release 0.219.0 ended at 8be38cb10fef4ecd56d09a43150ea10578b70cd6.
// Release 0.220.0 ended at 23c04f1c64cd28ad9fd63a31004bbfa40689f5c2.
// Release 0.221.0 ended at 7181e94070eea727359eb30e3d46cd02331fabd6.
// Release 0.222.0 ended at cad79c04fc235412542bc8c4368a5a294c8ae0b6.
// Release 0.223.0 ended at 3aaba26ac94d00c82949eb05c8a5c2b3d4b4277e.
// Release 0.224.0 ended at d20d0ae026ae81f9bcb10b005fbe887841f000e7.
// Release 0.225.0 ended at 8ab716c4c75d6cd1ec5fecd06a96230b2822589b.
// Release 0.226.0 ended at 0ccf80f52c47ac40041f6bbf8ba78e6c75f92909.
// Release 0.227.0 ended at 0c646b924aa7c71849667f511928fc58cc3191e5.
// Release 0.228.0 ended at 912e10d168acda778d3c65da6df792653c818760.
// Release 0.229.0 ended at a4f07afbbb1c4449950abe575e2775bd9ef87064.
// Release 0.230.0 ended at f3f971376a72add9abd1e5bd5054d323df9b516e.
// Release 0.231.0 ended at e44664ec0859058ea8922d4e1fe71446d8b54ade.
// Release 0.232.0 ended at b8dbd18c04714b8bb479bdf6e62ed25dbf027bcd.
// Release 0.233.0 ended at 026c9d87a517d6ad50f006acea50b9aa705cdc42.
// Release 0.234.0 ended at bdf2480d2d7dfe43610956830cf7b5ea9e45274e.
// Release 0.235.0 ended at f998c60ca1d23b7fb0b4a4d0ed87418f0e43e963.
// Release 0.236.0 ended at f0dcc707551b3b9b2e7c4fa3c17d9da87a26e88a.
// Release 0.237.0 ended at cdfbb9457be8d1a2eacc4ab98b131771e24c5648.
// Release 0.238.0 ended at b42c6f7d8e05695b20ec47e09043c2f5bce1b393.
// Release 0.239.0 ended at 1e87b52fb477abfd18e964a1ba6a4880e628c8c4.
// Release 0.240.0 ended at b4605717a21b3af4a725fb4605f55b6e3ec6a6af.
// Release 0.241.0 ended at e2911ac5ecca5e1d46c42ab6cfb052cc71eeb0f7.
// Release 0.242.0 ended at 6cfabef78c17163e7e2023b2c7412493751c66a8.
// Release 0.243.0 ended at da1708a3c6ce74b54843d01338a216bca98d445d.
// Release 0.244.0 ended at 699f181d4aede2ac2cc5cec5c47c74133455093c.
// Release 0.245.0 ended at 5520d53f3c4c4da0177d4c12b6d502ed1becb5df.
// Release 0.246.0 ended at 2b4aad3538724189784f518685bf9782be1158e0.
// Release 0.247.0 ended at 005f140ee36fdc1344ebbc1bbdb072ba9b67a605.
// Release 0.248.0 ended at 77dfd8e6a9e23d6673dd26935c194e58f54c1b3c.
// Release 0.249.0 ended at 74a48049636c6ab837602eb316470f019073e10e.
// Release 0.250.0 ended at cce7ed64cc5e460f883721009e69676b1f22c741.
// Release 0.251.0 ended at 52999b8acf98f9508015dc11d277ee949ef43883.
// Release 0.252.0 ended at d6a17db9622894e692cd66909bca2d45e4bfad65.
// Release 0.253.0 ended at 4565ece052d0b433f4e411b47fa74304428d781c.
// Release 0.254.0 ended at d8288c6d56b174425ec48e010a0f7e7d4f831770.
// Release 0.255.0 ended at 58e60cf207aa8b08e3d16178bab8cf0ee51e364b.
// Release 0.256.0 ended at 83a99619d5e2517fa04f12a8d5e5271ab94714ff.
// Release 0.257.0 ended at 3f37cda2b12678cad0d3dd18817769f14383fb41.
// Release 0.258.0 ended at acc5ec423ea1d8e1bf4d4f6111b1ee76e919742d.
// Release 0.259.0 ended at a3bea34da055c79ff877b78acfe6f4edaddbb6f4.
// Release 0.260.0 ended at ad139e7d530a16f93056c8cac120b512e02e5f22.
// Release 0.261.0 ended at 2999fadbb11fd179e872a51b25298276b0579945.
// Release 0.262.0 ended at bd124ae94aac55c0e58e4fadb10260b1c23f9ab4.
// Release 0.263.0 ended at a961158d149ba988bf1875a81216b596b05ad0bb.
// Release 0.264.0 ended at 7b02a0f7dba3d73491f935ab575fe95930b73220.
// Release 0.265.0 ended at 3cdc5361a972f8bfdd3e9705cfd9c38b876ab5d8.
// Release 0.266.0 ended at d8596d8fab9f7fdc3ea67ce9bafea9e4eb6aa7ab.
// Release 0.267.0 ended at e5049f07421917f9e9aa0881d44921e575741398.
// Release 0.268.0 ended at 73671713fd87c71b7d1c68a568db0d568d12026d.
// Release 0.269.0 ended at ebda55f9a764bd105492d5590de7bd14444d96bf.
// Release 0.270.0 ended at 0f1c5a73a7327fa5bbae8d257eca99933f074b58.
// Release 0.271.0 ended at a34d1425c083491e19a5a0c169d85b5775957ef4.
// Release 0.272.0 ended at 77f3003df609def612b17eba52a15856f4163ec0.
// Release 0.273.0 ended at c2f03ec806d8ec7b4237343222ade9c207207c60.
// Release 0.274.0 ended at 8ccba73209678bb739856d3fcb024637c05d99a0.
// Release 0.275.0 ended at 5842978b8c6c81e2a271495994bcba0d1b413058.
// Release 0.276.0 ended at 54cb7e2fea4c44cb96d98990a293f44d4376aaf7.
// Release 0.277.0 ended at 3d7e83af9b0e9848d99104cf77ca9b04086ae3ac.
// Release 0.278.0 ended at a42517a90391a324f31c286f6cc6fbe7fc81d0bc.
// Release 0.279.0 ended at 0a2ae1af0da114557e83920a5fa482cac7845559.
// Release 0.280.0 ended at 26274968f660b5a83ee294fcd416bae3dc48452d.
// Release 0.281.0 ended at e9783d16b5dfebd8ad6a60af62d3cf438958d860.
// Release 0.282.0 ended at 92c1929b24dd99a7dc112a435c821ef68f2abb1d.
// Release 0.283.0 ended at cd0f36d49c2fddc97d38c0b80b11b9929ec9137e.
// Release 0.284.0 ended at 128fc8a02aa564b94842ed5c457852fb0b9a9840.

/// The wave that the next release opens.
pub const OPEN: u16 = 78;

pub const ANIMAL_BREEDING: u16 = 3; // A02
pub const BOOK_CHAPTERS: u16 = 27; // track remaining book chapters and halve fun when finished (#229)
pub const ANIMAL_CARRIER: u16 = 3; // A05
pub const ANIMAL_CARRIER_IMPORT: u16 = 3; // A05
pub const ANIMAL_CARRIER_VEHICLE: u16 = 3; // A05
pub const ANIMAL_FISHING: u16 = 3; // A07
pub const B_ACTIVE_TILES: u16 = 3; // B11
pub const B_ACTIVE_TOOLS: u16 = 3; // B04
pub const B_ACTIVITY_DISPATCH: u16 = 3; // B01
pub const B_ACTIVITY_WORK: u16 = 3; // B01
pub const B_BODY_CLIMATE: u16 = 3; // B21
pub const B_CIRCULAR_SIGHT: u16 = 3; // CIRCLEDIST in sight and light
pub const B_CRAFT_IN_PROGRESS_IMPORT: u16 = 3; // B01, B02
pub const B_CRAFT_IN_PROGRESS_RESUME: u16 = 3; // B01, B02
pub const B_DARK_SIGHT: u16 = 4; // Character::get_vision_threshold
pub const B_EXACT_WEAR: u16 = 3; // B17
pub const B_FACTION_RECORDS: u16 = 3; // B24
pub const B_FLUID_STORAGE: u16 = 3; // B11
pub const B_IMPORT_BORDER_STEP: u16 = OPEN; // #406 gait and stamina across saved BN areas
pub const B_IMPORT_LIMITS: u16 = 3; // B13, B20
pub const B_IMPORT_SEED: u16 = 5; // The seed of the game rolls combat in an imported world
pub const B_ITEM_LABELS: u16 = 3; // B22
pub const B_LUA_STATE: u16 = 3; // B23
pub const B_MAP_MEMORY: u16 = 3; // B10
pub const B_MAP_RECORDS: u16 = 3; // B10, B12
pub const B_MONSTER_CLOCKS: u16 = 3; // B07
pub const B_MONSTER_ECOLOGY: u16 = 3; // B07
pub const B_MONSTER_PURSUIT: u16 = 3; // B07
pub const B_OLD_VERSIONS: u16 = 3; // B16
pub const B_OPEN_VESSELS: u16 = 4; // BN drinks standing on the ground
pub const B_OVERMAP_HORDES: u16 = 3; // B12
pub const B_OWN_LIGHT: u16 = 7; // Character::active_light has carried lights only
pub const B_PARTIAL_CONSTRUCTION: u16 = 3; // B10
pub const B_PLANTED_CROPS: u16 = 3; // B19
pub const B_SEALED_CANS: u16 = 3; // B06
pub const B_SURVIVOR_EFFECTS: u16 = 3; // B08
pub const B_TAINTED_FOOD: u16 = 3; // B05
pub const B_TERMINALS: u16 = 3; // B18
pub const B_SCENARIO_NEIGHBORS: u16 = 3; // Visible scenario areas
pub const B_UNSAVED_AREAS: u16 = 3; // B13
pub const B_VEHICLE_CONTENTS: u16 = 3; // B09
pub const B_VEHICLE_LINKS: u16 = 3; // B09
pub const B_VEHICLE_PARTS: u16 = 3; // B09
pub const B_WORLD_OPTIONS: u16 = 3; // B14
pub const BIONIC_ENCHANTMENTS: u16 = 30; // #230 installed bionic enchantments
pub const BIONIC_LEARNED_SPELLS: u16 = 32; // #282 bionic learned_spells teach/forget on install/removal
pub const BIONIC_SCENARIO_SURGERY: u16 = OPEN; // #674 allow installing implemented scenario and wave CBMs via surgery
pub const ENCHANTMENT_BONUS_DODGE: u16 = 32; // #283 BONUS_DODGE enchantment on dodge attempts
pub const ENCHANTMENT_CLIMATE_CONTROL: u16 = 32; // #284 CLIMATE_CONTROL* enchantments in thermal tick
pub const ENCHANTMENT_MOVE_COST: u16 = 45; // MOVE_COST enchantment values (Arcana/MagicalNights/Aftershock)
pub const ENCHANTMENT_CLAIRVOYANCE: u16 = 45; // CLAIRVOYANCE enchantment values (Arcana/relics/effects)
pub const RELIC_ENCH_EFFECTS: u16 = 45; // #439 apply base_enchantments of relic/bionic ench_effects
pub const BAG_GROUPS: u16 = 11; // item_drop_token, pickup::reorder_for_dropping
pub const BOOK_FUN: u16 = 5; // the mood of reading, avatar::read
pub const CARRY_OVERLOAD: u16 = 4; // 4x limit of pick_one_up, burn_move_stamina, suffer_while_awake
pub const WORN_WEIGHT_CAPACITY_BONUS: u16 = 48; // #499 worn armor/belt weight_capacity_bonus in carry capacity
pub const COMBAT_ARMED_BOMBS: u16 = 3; // C15
pub const COMBAT_ATTACK_REGISTRY: u16 = 3; // C10
pub const COMBAT_ATTACK_REGISTRY_CONTRACT: u16 = 3; // shared code
pub const COMBAT_BARB_SHOTS: u16 = 5; // ranged_mutation
pub const COMBAT_BARS: u16 = 5; // iexamine::bars
pub const COMBAT_AUTO_TECHNIQUES: u16 = 8; // manual_combat_mode is off
pub const COMBAT_BLAST_BREACH: u16 = 3; // C22
pub const COMBAT_BLAST_FLING: u16 = 3; // C22
pub const COMBAT_BOSS_POWERS: u16 = 3; // C03, C10
pub const COMBAT_BRITTLE_WEAPONS: u16 = 3; // C29
pub const COMBAT_BURNING_AMMO: u16 = 3; // C21
pub const COMBAT_CHICKENBOT: u16 = 4; // C10
pub const COMBAT_CONDITIONS: u16 = 3; // C05
pub const COMBAT_CONTACT_ATTACKS: u16 = 3; // C05, C11
pub const COMBAT_CONTROL_ATTACKS: u16 = 3; // C10
pub const COMBAT_COVER_DAMAGE: u16 = 3; // C26
pub const COMBAT_CROWDS: u16 = 5; // births of special attacks
pub const COMBAT_DEPLOYERS: u16 = 3; // C09
pub const COMBAT_DISABLING_AMMO: u16 = 3; // C21
pub const COMBAT_EDGE_MELEE: u16 = 3; // Scenario borders
pub const COMBAT_EDGE_REACH: u16 = 53; // reach.rs, edges.rs: cross-border reach weapon attacks (#234)
pub const COMBAT_EMP_ELECTRIC_FIELD: u16 = OPEN; // #629 EMP blasts disable and damage ELECTRIC_FIELD monsters
pub const COMBAT_EMP_MACHINES: u16 = 3; // C02
pub const COMBAT_FIRE_TWOHAND_ARMS: u16 = OPEN; // #663 require two working arms to fire FIRE_TWOHAND weapons
pub const COMBAT_FLAMING_WEAPONS: u16 = 3; // C15
pub const COMBAT_FLASH_AND_GAS: u16 = 3; // C02
pub const COMBAT_FLAT_SHOTS: u16 = 3; // C21
pub const COMBAT_FORAGING: u16 = 3; // C07
pub const COMBAT_FUNGAL_ATTACKS: u16 = 3; // C03, C08
pub const FUNGUS_ADVANCED_OPTIONS: u16 = 37; // #376 dangerous_fungi FUNGUS_ADVANCED attack and 7 options
pub const COMBAT_GLOWING_BILE: u16 = 5; // mattack::boomer_glow
pub const COMBAT_GUN_PAYLOADS: u16 = 3; // C01
pub const COMBAT_GUN_TARGETS: u16 = 3; // C01
pub const COMBAT_HALLUCINATIONS: u16 = 3; // C14
pub const COMBAT_HIT_REACTIONS: u16 = 3; // C13
pub const COMBAT_INCENDIARIES: u16 = 3; // C15
pub const COMBAT_KNOCKBACK: u16 = 3; // C17
pub const COMBAT_LINE_OF_FIRE: u16 = 3; // C18
pub const COMBAT_MONSTER_GAIT: u16 = 3; // C04, C27
pub const COMBAT_MONSTER_MOOD: u16 = 3; // C12
pub const COMBAT_MONSTER_SPELLS: u16 = 3; // C06
pub const COMBAT_MONSTER_TARGETS: u16 = 3; // C04, C23
pub const COMBAT_MONSTER_TRAILS: u16 = 3; // C11
pub const COMBAT_MONSTER_VEHICLES: u16 = 3; // C04, C24
pub const COMBAT_OFFSCREEN_FLOORS: u16 = 3; // C19
pub const COMBAT_PLANT_ATTACKS: u16 = 3; // C03, C08
pub const COMBAT_REACH_SQUARES: u16 = 5; // Character::reach_attack
pub const COMBAT_REMOTE_TRAP_HALT: u16 = 63; // ignore remote trap hits on non-player/non-follower targets in survivor_fought (#541)
pub const COMBAT_RESIDENT_ROUNDS: u16 = 5; // rounds of residents that stun or poison
pub const COMBAT_RESIDENT_TARGETS: u16 = 3; // C23
pub const COMBAT_SELF_DESTRUCT: u16 = 3; // C03, C09
pub const COMBAT_SELF_DESTRUCT_CREDIT: u16 = 70; // #561 a gasbag or bomb carrier that destroys itself gives no kill credit
pub const COMBAT_SHOT_GRADING: u16 = 3; // C04, C20
pub const COMBAT_SHOT_PATHS: u16 = 3; // C20, C21
pub const COMBAT_SHRIEK_STUN_PROTECTION: u16 = OPEN; // #627 SHRIEK_STUN respects hearing_protection, adv_hearing_protection, bio_earplugs and deaf immunity
pub const COMBAT_SPELL_TARGETS: u16 = 5; // mon_spellcasting_actor
pub const COMBAT_STEALTH_AND_GLOW: u16 = 3; // C11, C30
pub const COMBAT_STRANGE_TRAPS: u16 = 3; // C16
pub const COMBAT_SUPPORT_ATTACKS: u16 = 3; // C10
pub const COMBAT_SWARM_ATTACKS: u16 = 3; // C03, C10
pub const COMBAT_SWARM_SACRIFICE: u16 = 70; // #379 pods and blobs that sacrifice themselves give no kill credit
pub const COMBAT_RATKING_CURSE: u16 = 55; // RATKING applies 3m rat effect within 10 tiles and clears on death (#493)
pub const COMBAT_TEMPLE_TRAPS: u16 = 3; // C16
pub const COMBAT_THROW_COST_AND_DAMAGE: u16 = 78; // #572 skill discount and one kinetic term at projectile speed
pub const COMBAT_TIMED_SUMMONS: u16 = 3; // C06, C09
pub const COMBAT_TOOLS: u16 = 3; // C15
pub const COMBAT_UNCANNY_ATTACKS: u16 = 3; // C10
pub const COMBAT_WEAPON_PRACTICE: u16 = 3; // C25
pub const COMBAT_WHIP_DISARM: u16 = 27; // Character::reach_attack WHIP_DISARM
pub const COMBAT_ZOMBIFIED_CORPSES: u16 = 3; // C28
pub const DEBUG_DREAM_MENU: u16 = 35; // #331 hidden debug menu unlocked by dreamjourneymazitenshi!!!
pub const EFFECT_BASE_ENCHANTMENTS: u16 = 38; // #397 effect_type base_enchantments values and hit effects
pub const EFFECT_IMMUNITY_FLAGS: u16 = 58; // BN EFFECT_*_IMMUNE and EFFECT_FEATHER_FALL effect flags
pub const EFFECT_VISION_FLAGS: u16 = 63; // BN EFFECT_INVISIBLE and EFFECT_NIGHT_VISION effect flags
pub const FURNITURE_GRAB: u16 = 5; // game::grabbed_furn_move
pub const FURNITURE_ZONES: u16 = 17; // game::grabbed_furn_move over a border and a ramp
pub const F_NATIVE_CASES: u16 = 3; // shared code
pub const F_PLANNED_MODULES: u16 = 3; // shared code
pub const F_SITE_WORK: u16 = 3; // shared code
pub const F_SITE_WORK_CONTRACT: u16 = 3; // shared code
pub const F_WORLD_TABLE: u16 = 3; // shared code
pub const ITEMS_ACTIVE_TOOLS: u16 = 3; // I01
pub const ITEMS_ARMOR_PLATES: u16 = 13; // the slots of Character::can_wear
pub const ITEMS_BUTCHERY_METHODS: u16 = 3; // I18, I19
pub const ITEMS_BUTCHERY_YIELDS: u16 = 3; // I18, I19
pub const ITEMS_CBM_FAULTS: u16 = 8; // a CBM has only fault_bionic_nonsterile
pub const ITEMS_CBM_INFRESIST: u16 = 12; // INFRESIST of install_bionic_actor::can_use
pub const ITEMS_CHARGER_TARGETS: u16 = OPEN; // #633 recharge RECHARGE/USE_UPS tools and nested cells on f_charger
pub const ITEMS_CLOTHING_MODS: u16 = 3; // I11
pub const ITEMS_CONSTRUCTION_LEVELS_RAMPS: u16 = 3; // I13
pub const ITEMS_CONSTRUCTION_LEVELS_STAIRS: u16 = 3; // I13
pub const ITEMS_CONSTRUCTION_LEVELS_SUPPORT: u16 = 3; // I13
pub const ITEMS_CONSTRUCTION_SPECIAL: u16 = 3; // I13
pub const ITEMS_CRAFTING_SPEED_MULT: u16 = OPEN; // #662 apply CRAFTING_SPEED_MULT to Wave 2+ crafting speed
pub const ITEMS_DEATH_LOOT: u16 = 3; // I23
pub const ITEMS_DECONSTRUCTION_CONDITIONS: u16 = 3; // I13
pub const ITEMS_DECONSTRUCTION_TAKE_APART: u16 = 3; // I13
pub const ITEMS_DEPLOYABLES: u16 = 3; // I10
pub const ITEMS_DISSECTION: u16 = 3; // I18, I21
pub const ITEMS_EAT_CONTAINED: u16 = 14; // Character::can_consume / get_consumable_from for nested solid food
pub const ITEMS_ENCUMBRANCE_EFFECTS: u16 = 3; // I12
pub const ITEMS_ENGINE_FAULTS: u16 = 3; // I21
pub const ITEMS_FERMENTERS_MILL: u16 = 3; // I06
pub const ITEMS_FERMENTERS_VATS: u16 = 3; // I06
pub const ITEMS_FIRESTARTING: u16 = 3; // I08
pub const ITEMS_FOOD_HEATING: u16 = 3; // I07
pub const ITEMS_FURNACES_COOKER: u16 = 3; // I06
pub const ITEMS_COOKER_VISIONS: u16 = OPEN; // multicooker_hallu
pub const ITEMS_FURNACES_DELAYED: u16 = 3; // I06
pub const ITEMS_FURNACES_KILNS: u16 = 3; // I06
pub const ITEMS_FURNACES_POWER: u16 = 3; // I06
pub const ITEMS_FURNITURE_TOOLS: u16 = 3; // I05
pub const ITEMS_GUN_AUXILIARY_AUX: u16 = 3; // I16
pub const ITEMS_GUN_AUXILIARY_UPS: u16 = 3; // I16
pub const ITEMS_GUN_QUICK_WIELD: u16 = 78; // Offer straps and lanyards with the fire key.
pub const ITEMS_GUN_SLINGS: u16 = 9; // IS_ARMOR gunmods (shoulder_strap, pistol_lanyard, belt_clip)
pub const ITEMS_GUN_UPKEEP_CLOG: u16 = 3; // I21, I24, I26
pub const ITEMS_GUN_UPKEEP_REPAIR: u16 = 3; // I21, I24, I26
pub const ITEMS_GUN_UPKEEP_WEAPONS: u16 = 3; // I21, I24, I26
pub const ITEMS_HAND_CRANK_CHARGER: u16 = 70; // #381 only a carried charger can power hand-crank work
pub const ITEMS_HAND_REACH: u16 = 7; // item::obtain, avatar::wield and w/W of the pickup list, also from cargo
pub const ITEMS_FILL_BUCKETS: u16 = 5; // allow_bucket of get_remaining_capacity_for_liquid
pub const ITEMS_HOLSTERS: u16 = 3; // I02
pub const ITEMS_IMPORT_STATE: u16 = 3; // I20
pub const ITEMS_LAYERED_GLOVES: u16 = 7; // Character::can_wear layers gloves in new games
pub const ITEMS_WORN_SUPPLIES: u16 = 13; // armor_data of canteens, ropes, belts and bows
pub const ITEMS_LAYER_PENALTY: u16 = 3; // The + of the encumbrance rows
pub const ITEMS_METAL_CUTTING: u16 = 3; // I15
pub const ITEMS_NESTED_STORAGE_CORE: u16 = 3; // I09
pub const ITEMS_NESTED_STORAGE_IMPORT: u16 = 3; // I09
pub const ITEMS_NESTED_STORAGE_MOVES: u16 = 3; // I09
pub const ITEMS_NESTED_STORAGE_USE: u16 = 3; // I09
pub const ITEMS_OWNERSHIP: u16 = 3; // I22
pub const ITEMS_PACKAGES: u16 = 3; // I17
pub const ITEMS_POCKET_DIMENSION: u16 = 19; // BN iuse_pocket_dimension / pocket_dimension_key
pub const ITEMS_SPELL_TARGETS: u16 = 68; // #502 aim item spells and spend charges on success
pub const ITEMS_CAST_SPELL: u16 = 50; // #502 BN cast_spell_actor item use_action
pub const ITEMS_EMBEDDED_TOOL_RELOAD: u16 = 56; // #529 reload embedded-charge non-battery TOOL/TOOL_ARMOR items
pub const ITEMS_DEFAULT_MAG_COUNT: u16 = 67; // #387 load standalone magazines with default ammo count on ground spawn
pub const ITEMS_PLACE_TRAP: u16 = 4; // BN place_trap_actor
pub const ITEMS_POWER_ARMOR: u16 = 3; // I12, X03
pub const ITEMS_RADIO_CONTROL: u16 = 3; // I28
pub const ITEMS_RECIPE_LEARNING: u16 = 3; // I27
pub const ITEMS_RELIC_ACTIVE: u16 = 3; // I14, X03
pub const ITEMS_ACTIVE_RELIC_TOOLS: u16 = 52; // #515 allow activating active relics/tool armors
pub const ITEMS_RELIC_PASSIVE_GRANTS: u16 = 3; // I14
pub const ITEMS_RELIC_MUTATIONS_LISTED: u16 = 60; // #534 include relic-granted mutations in World::mutations()
pub const ITEMS_RELIC_PASSIVE_SUMS: u16 = 3; // I14
pub const ITEMS_RESTRICT_HANDS_ARMS: u16 = OPEN; // #682 RESTRICT_HANDS wearables require two working arms
pub const ITEMS_RUNNING_EFFECTS: u16 = 3; // I01
pub const ITEMS_SALVAGE: u16 = 3; // I25
pub const ITEMS_SPILL_RECOVERY: u16 = 3; // I24
pub const ITEMS_SPLIT_ARMOR: u16 = 3; // I12
pub const ITEMS_THROW_WORN: u16 = 3; // BN plthrow
pub const ITEMS_TOOLMODS: u16 = 3; // I17
pub const ITEMS_UNWEIGHED: u16 = 5; // i_add and reloads ignore the weight, i_add_or_drop does not
pub const ITEMS_UPS: u16 = 3; // I29, X02
pub const ITEMS_WIELDED_COMPONENT: u16 = 4; // crafting_inventory takes primary_weapon()
pub const ITEMS_WORK_HELPERS: u16 = 3; // I13
pub const ITEMS_WIELD_ANY: u16 = 5; // Character::can_wield takes every solid item
pub const ITEMS_WIELD_STACK: u16 = 11; // item::merge_charges, a whole pile in the hands
pub const ITEMS_SELL_PILE: u16 = 17; // part of a held pile in item_pricing, unwield ask on full bag
pub const ITEMS_WIELD_STACK_CHECK: u16 = 20; // tighten non-stackable charge-pile validation in snapshot restore
pub const ITEMS_UNDRESS_TUMBLE: u16 = 11; // drop_invalid_inventory after a garment goes into the hands
pub const ITEMS_REPORT_HELD: u16 = 11; // a mission counts primary_weapon() in imported worlds too
pub const ITEMS_WRITTEN_STOCK: u16 = OPEN; // Keep the physical copy when its text varies.
pub const ITEMS_WORN_COMPONENT: u16 = 5; // crafting_inventory takes worn
pub const LUA_CHARACTER_HOOKS: u16 = 3; // L01
pub const LUA_CONSOLE_DESPAWN: u16 = 3; // L03
pub const LUA_CORE_DEVICES: u16 = 3; // L04
pub const LUA_CORE_EVENTS_COOKING: u16 = 3; // L04
pub const LUA_CORE_EVENTS_MOPPING: u16 = 3; // L04
pub const LUA_CORE_EVENTS_OTHERS: u16 = 3; // L04
pub const LUA_CORE_EVENTS_TEAR: u16 = 3; // L04
pub const LUA_CORE_PLUMBING: u16 = 3; // L04
pub const LUA_CORE_TRAITS: u16 = 3; // L04
pub const LUA_CREATURE_HOOKS: u16 = 3; // L01
pub const LUA_DATA_TABLES_ACTIONS: u16 = 3; // L01
pub const LUA_DATA_TABLES_MAPGEN: u16 = 3; // L01
pub const LUA_HOOK_BUS_ITEMS: u16 = 3; // L01
pub const LUA_HOOK_BUS_REGISTRY: u16 = 3; // L01
pub const LUA_LIVE_API: u16 = 3; // LUAAPI
pub const LUA_MECH_VISION: u16 = 3; // L03
pub const LUA_OPTION_EFFECTS: u16 = 3; // L05
pub const LUA_PERKS: u16 = 3; // L02
pub const LUA_WORLD_HOOKS: u16 = 3; // L01
pub const MAGIC_MANA_BONUSES: u16 = 26; // mutation mana_modifier/multiplier/regen_multiplier and MANA_CAP/MANA_REGEN enchantments
pub const MAGIC_STARTING_SPELLS: u16 = 30; // #214 profession spells and trait spells_learned granted at start
pub const MAGIC_ARCANA_EXERTION: u16 = 54; // #519 magic_sign_exertion aftermath and Arcana sign spells
pub const MAGIC_ARCANA_SIGN_PROFS: u16 = 57; // #519 hardened_senses and capacitance (zapped + mod_moves) Arcana signs
pub const MAGIC_ARCANA_EVIL_MIMIC: u16 = 64; // #544 arcana_react_evil_mimic intermittent effect on stormbringer/bloodscourge
pub const MAGIC_ARCANA_EVIL_MIMIC_STANDALONE: u16 = 67; // #547 arcana_evil_mimic PLAYED rule for standalone bn,Arcana without MagicalNights
pub const MISC_ACTIVITIES: u16 = 3; // X03
pub const MISC_DIARY: u16 = 3; // X04
pub const W_DIARY_DELETE_CONFIRM: u16 = 51; // confirm before deleting a diary page (#509)
pub const MISC_INSTRUMENTS_CAMERA: u16 = 3; // X02
pub const MISC_INSTRUMENTS_METERS: u16 = 3; // X02
pub const MISC_INSTRUMENTS_SURVEY: u16 = 3; // X02
pub const MISC_INSTRUMENTS_WIRING: u16 = 3; // X02
pub const MISC_SCORES_MEMORIAL: u16 = 3; // X01
pub const MISC_STATISTICS_EVENTS: u16 = 3; // X01
pub const MISC_STATISTICS_GOALS: u16 = 3; // X01
pub const MISC_SURFACE_TOOLS: u16 = 3; // X02
pub const PAINTER_SETTINGS: u16 = 77; // X02
pub const MISC_TUTORIAL: u16 = 3; // X04
pub const MISC_TUTORIAL_DOSES: u16 = 7; // tutorial_game::post_action ACTION_EAT
pub const MISC_TUTORIAL_STOCK: u16 = 7; // mapgen_tutorial spawns each item once
pub const MUTATION_FAKE_ITEMS: u16 = 63; // BN mut_enchantments fake_items tool qualities (Arcana dragon claws, burrowing)
pub const MUTATION_HIT_EFFECTS: u16 = 34; // #354 mutation enchantments hit_you_effect and hit_me_effect triggers
pub const MUTATION_NO_CBM_ON_BP: u16 = 30; // #276 mutation no_cbm_on_bp blocks CBM installation on listed body parts
pub const MUTATION_WATER_WEAKNESS: u16 = 30; // #275 mutation weakness_to_water damages wet body parts per minute
pub const MONSTER_ATTENTION: u16 = 70; // #353 safe mode and nearby creatures use the survivor’s current attention effect
pub const MONSTER_SHIPBOARD: u16 = 30; // onboard creature hull acoustics, dormancy, and anti-scuttling
pub const NPC_AGGRESSION: u16 = 3; // N10
pub const NPC_BACKLOG: u16 = 3; // N05
pub const NPC_CLASS_LESSON: u16 = 3; // N05
pub const NPC_COMBAT_SHOOTING: u16 = 3; // N08
pub const NPC_COMBAT_THREAT: u16 = 3; // N08
pub const NPC_DEFENSE: u16 = 3; // N07
pub const NPC_DIALOGUE_PROGRESS: u16 = 3; // N01
pub const NPC_DIALOGUE_UI: u16 = 3; // N01
pub const NPC_DIRECT_CONTROL: u16 = 3; // N09
pub const NPC_DISTANT_FOLLOWERS: u16 = 3; // N06
pub const NPC_FOLLOW_ALLY: u16 = 7; // talk_function::follow, stop_guard, assign_guard
pub const NPC_HUB_TRANSPORT: u16 = 3; // N03
pub const NPC_IMPORTED_BODY_BODY: u16 = 3; // N04
pub const NPC_IMPORTED_BODY_IMPORT: u16 = 3; // N04
pub const NPC_ISHERWOOD_RESCUE: u16 = 69; // #342 Chris can lead Carlos's visitor to the tower
pub const NPC_KOREAN_NAMES: u16 = 13; // data/names/ko.json for the residents with a rolled name
pub const NPC_MISSION_COLLAPSE: u16 = 3; // N03
pub const NPC_MISSION_DAYS: u16 = 4; // Mission days since the cataclysm
pub const NPC_ORDERS: u16 = 3; // N09
pub const NPC_RANDOM: u16 = 3; // N11
pub const NPC_STARTING_GEAR: u16 = 3; // N04, N08
pub const NPC_STRIDE_GEAR: u16 = 23; // Character::run_cost footwear, SLOWS_MOVEMENT, ROLLER_* for NPCs
pub const NPC_SURVIVAL: u16 = 3; // N08
pub const NPC_TALK_LABOR: u16 = 28; // TALK_ACTIVITIES camp-work orders
pub const NPC_THEFT_RECORDS: u16 = 12; // Older games lack the record of a stolen thing and are not refused
pub const NPC_TRADE_BARTER: u16 = 3; // N02
pub const NPC_TRADE_LIQUIDS: u16 = 9; // item::in_its_container of npc::shop_restock
pub const NPC_TRADE_OFFER: u16 = 7; // talk_function::start_trade alone opens a trade
pub const NPC_TRADE_RESTOCK: u16 = 3; // N02
pub const NPC_TRAIT_HEALTH: u16 = 5; // recalc_hp counts the traits of the class
pub const NPC_WORK: u16 = 3; // N09
pub const NPC_WORN_BLADES: u16 = 4; // starting_clothes, can_wear
pub const OM_REGION_SETTINGS: u16 = 31; // regional_settings default_oter, river_scale, lake and forest settings
pub const PATHFINDING_STOCKFISH_OPTIONS: u16 = 40; // #407 remaining 4 pathfinding_stockfish options
pub const PET_HABITS: u16 = 3; // A08
pub const POSTURE_MOVES: u16 = 3; // avatar::set_movement_mode
pub const RELIC_HIT_EFFECTS: u16 = 33; // #322 enchantment hit_you_effect and hit_me_effect triggers
pub const RELIC_INTERMITTENT_ACTIVATION: u16 = 56; // BN enchantment intermittent_activation periodic spells
pub const RELIC_EMITTER: u16 = 59; // BN enchantment emitter per-second field emission
pub const RELIC_IMMUNE_EFFECTS: u16 = 62; // BN enchantment immune_effects timed effect immunity
pub const ENCHANTMENT_FIRE_FIELD_IMMUNE: u16 = 66; // BN enchantment FIRE_FIELD_IMMUNE flag
pub const ROBOT_AMMO_OVERFLOW: u16 = 3; // A03
pub const ROBOT_CONTAINED_ITEMS: u16 = 3; // A04
pub const ROBOT_DEPLOY: u16 = 3; // A03
pub const ROBOT_LAW: u16 = 3; // A01
pub const ROBOT_MENU_HOOKS: u16 = 3; // A03
pub const ROBOT_NEW_GAMES: u16 = 8; // mechs and pets of a start without BN import
pub const ROBOT_NURSE: u16 = 3; // A01
pub const ROBOT_SOCIAL: u16 = 3; // A01
pub const SENSES_KINDS: u16 = 10; // avatar::memorize_tile
pub const SENSES_KINDS_PACK: u16 = 28; // varint+base64 save packing for remembered square kinds
pub const SENSES_LIGHT: u16 = 10; // map::generate_lightmap, shadowcasting.cpp
pub const SENSES_MEMORY_RLE: u16 = 27; // delta-RLE save encoding for remembered map glyphs
pub const SENSES_VEHICLES: u16 = 18; // cata_tiles::draw_vpart map memory
pub const SM_ABLAZE: u16 = 3; // S21
pub const SM_ADDICTION: u16 = 3; // S01
pub const SM_BIONIC_COMBAT: u16 = 3; // M05
pub const SM_BIONIC_SENSES: u16 = 3; // M05
pub const SM_BIONIC_SURVIVAL: u16 = 3; // M05
pub const SM_CBM_SLOTS: u16 = 5; // CBM_SLOTS_ENABLED of imported and valley characters
pub const SM_CLIMATE_GEAR: u16 = 3; // S15, S22
pub const SM_CRAVING_CLOCK: u16 = 7; // add_morale lasts an hour without a time
pub const SM_DIET: u16 = 3; // S06, S19
pub const SM_DIVING: u16 = 3; // S14
pub const SM_DREAMS: u16 = 3; // S10
pub const SM_DRUGS: u16 = 3; // S02, S03
pub const SM_EXERCISE: u16 = 3; // S07
pub const SM_FIELD_CONTACT: u16 = 3; // S09
pub const SM_FOOD_ACTIONS: u16 = 3; // Harmful food, seeds and the towel
pub const SM_HYGIENE: u16 = 3; // S13
pub const SM_HYGIENE_BLOOD: u16 = 3; // S13
pub const SM_MANUALS: u16 = 3; // Reading a manual teaches its style
pub const SM_IMPORT_BODY: u16 = 3; // M02
pub const SM_ITEM_USE: u16 = 3; // S02
pub const SM_MARLOSS: u16 = 3; // M03
pub const SM_MUTATION_BODY_POWERS: u16 = 3; // M07
pub const SM_MUTATION_NEWS: u16 = 71; // #552 announce each mutation gained from a dose
pub const SM_MUTATION_SPAWN_POWERS: u16 = 3; // M07
pub const SM_ACTION_SOUND: u16 = 25; // Keep peak heard sound of a long action past ACOUSTIC_WINDOW
pub const SM_NATURAL_BODY: u16 = 3; // M06
pub const SM_NATURAL_HEALING: u16 = 4; // Character::healing_rate and rest_quality
pub const SM_NO_THIRST: u16 = 27; // NO_THIRST and M_DEPENDENT reset thirst to 0 per BN update_stomach
pub const SM_OPERATIONS: u16 = 8; // ACT_OPERATION cannot be suspended
pub const SM_PARKED_FIELDS: u16 = 3; // S17
pub const SM_RADIATION: u16 = 3; // S16
pub const SM_RADIATION_SPEED: u16 = OPEN; // #631 apply BN irradiated speed penalty instead of legacy rad/20
pub const SM_RADIATION_STRENGTH: u16 = 7; // Radiation weakens in worlds without surgery too
pub const SKILL_BOOST_MOD: u16 = 30; // #223 StatsThroughSkills skill_boost records
pub const SM_READING_LIGHT: u16 = 13; // avatar::get_book_reader and time_to_read ask for light
pub const SM_READING_SPEED: u16 = 4; // Character::read_speed outside the RPG rules
pub const SM_REBREATHER: u16 = 8; // REBREATHER of Character::suffer_while_underwater
pub const SM_RECREATION: u16 = 3; // S06
pub const SM_PORTABLE_MINIGAMES: u16 = 19; // BN portable_game 6-game menu and minigame scoring
pub const SM_SENSES: u16 = 3; // S15, S20
pub const SM_SKATE_BALANCE: u16 = 23; // ROLLER_* dodge penalty and REQUIRES_BALANCE knockdown on hit
pub const SM_SLEEP: u16 = 3; // S11, S18
pub const SM_SPELL_BODY: u16 = 3; // M01
pub const SM_SPELL_WORLD: u16 = 3; // M01
pub const SM_START_THIRST: u16 = 25; // New survivors start at thirst 1 (Hydrated) per BN start_game
pub const SM_STAT_GROWTH: u16 = 3; // S12
pub const STAT_GROWTH_FROM_MOD: u16 = 28; // #222 STATS_THROUGH_KILLS mod enables stat growth
pub const SM_STRIDE_GEAR: u16 = 12; // SLOWS_MOVEMENT and ROLLER_* of Character::run_cost
pub const SM_SWIM_GEAR: u16 = 8; // fins, paws and webs of Character::swim_speed, run_cost
pub const SM_TRAIT_MODIFIERS: u16 = 4; // recalc_hp and hearing_ability of traits
pub const SM_TRAIT_SYMPTOMS: u16 = 3; // S15
pub const SM_TRANSLOCATOR: u16 = 3; // M04
pub const SM_TREATMENT: u16 = 3; // S04, S05
pub const SM_VITAMINS: u16 = 3; // S08
pub const SPELL_LEARN_SPELLS: u16 = 33; // #319 SPELL learn_spells unlocks linked spells on level-up
pub const SPELL_VERBAL_MOUTH_ENCUMBRANCE: u16 = OPEN; // #601 VERBAL mouth encumbrance and SILENT_SPELL/SUBTLE_SPELL in spell failure
pub const SURVIVOR_FACING: u16 = 18; // persist survivor facing across reload and refresh
pub const UI_ADVANCED_INVENTORY: u16 = 3; // U05
pub const UI_CLOCK_ALARM: u16 = 3; // U06
pub const UI_LOOK: u16 = 3; // U05
pub const UI_LOOT_SORTING: u16 = 3; // U01
pub const UI_MULTI_WORK_BUILD: u16 = 3; // U01
pub const UI_MULTI_WORK_FARM: u16 = 3; // U01
pub const UI_MULTI_WORK_GATHER: u16 = 3; // U01
pub const UI_OVERMAP_OVERLAYS: u16 = 18; // TOGGLE_HORDES (H) and TOGGLE_OVERMAP_WEATHER (w)
pub const UI_OVERMAP_TRAVEL: u16 = 3; // U02
pub const UI_PICKUP_RULES: u16 = 3; // U02
pub const UI_SAFE_MODE: u16 = 3; // U02
pub const UI_SOUNDPACK: u16 = 3; // U07
pub const UI_TRANSLATION_LOADER: u16 = 3; // U03
pub const UI_WORLD_SETUP: u16 = 14; // World options of a mod and BN evolution defaults in a new game
pub const V_FLIGHT: u16 = 15; // rotors, wings, balloons and the open air above every place
pub const VEH_FLIGHT_ROOF_SUPPORT: u16 = OPEN; // flight/climb.rs: require full floor support to land an aircraft above ground (#652)
pub const VEH_FLIGHT_TERRAIN_SUPPORT: u16 = 34; // flight/climb.rs: ignore impassable ground furniture when checking z-1 support (#340)
pub const UI_WORLD_OPTIONS: u16 = 5; // the page of the current world
pub const UNDERGROUND_DYNAMIC_TEMP: u16 = 35; // #361 UNDERGROUND_TEMPERATURE_INFLUENCED_BY_SURFACE blends z=-1/-2 with surface
pub const VEH_ACCESS_DOORS: u16 = 3; // V01, V15
pub const VEH_ACCESS_SEATS: u16 = 3; // V01, V15
pub const VEH_ANIMAL_ENGINE: u16 = 30; // animal-only wagons/harnesses start, move, and steer with reins
pub const VEH_AUTODRIVE: u16 = 3; // V02
pub const VEH_BOAT_DRY_DRAG: u16 = 47; // nudge.rs: allow grabbing and dragging boat-only craft over passable dry land (#501)
pub const VEH_BOAT_UNBEACH: u16 = 31; // drive.rs: allow half-grounded boats to slide off dry shore into water
pub const VEH_BEDDING: u16 = 76; // BN base_comfort_value and floor_warmth on vehicle mounts
pub const VEH_COMFORT: u16 = 3; // V10
pub const VEH_CRUISE: u16 = 3; // V02
pub const VEH_CRUISE_PEDALS: u16 = 68; // #392 speed keys set a target before the next turn
pub const VEH_DIAGONAL_MOUNTS: u16 = 72; // #228 BN vehicle::rotate_to_world and rotate_to_local
pub const VEH_DECKS: u16 = 16; // B09, vehicles of several decks (BN 10803)
pub const VEH_BOAT_DECK_WALK: u16 = 33; // decks.rs: floating watercraft decks are walkable over deep water (#330)
pub const VEH_BOAT_DECK_DRY: u16 = 36; // mobility.rs, ablaze.rs: floating boardable boat decks are dry over water (#377)
pub const VEH_SAFE_EXIT: u16 = 41; // riders.rs: exit_square requires reachable interior path without crossing hostiles and prefers clear exits (#414)
pub const VEH_DOOR_FITTINGS: u16 = 3; // V01
pub const VEH_DOOR_MOTOR_NETWORK_POWER: u16 = OPEN; // #582 DOOR_MOTOR checks and draws from the shared vehicle power network
pub const VEH_ELECTRIC_REVERSE: u16 = 68; // #560 an enabled electric motor gives full reverse thrust
pub const VEH_FARM: u16 = 3; // V10
pub const VEH_FLUID_PUMP: u16 = 19; // vehicle-to-vehicle, vehicle-to-grid, and source/grid-to-vehicle pumping
pub const VEH_UPPER_DECK_TRANSFER_ENGINE: u16 = OPEN; // #583 check lead deck engine state for upper-deck siphoning, pouring, and pumping
pub const VEH_FUEL_LEAK: u16 = 3; // V17
pub const VEH_IDLE_CRUISE_LOAD: u16 = 68; // Check the next cruise step after idle fuel is consumed.
pub const VEH_FUEL_LOAD_SCALING: u16 = 45; // power.rs, drive.rs, save.rs: scale drive fuel demand by acoustics::load and driving skill (#460)
pub const VEH_FUNNEL_PURIFIER: u16 = OPEN; // #598 rain funnels purify water with a working WATER_PURIFIER
pub const VEH_GENERATORS: u16 = 3; // V18
pub const VEH_HARNESS: u16 = 3; // V12
pub const VEH_IGNITION: u16 = 3; // V05, V06
pub const VEH_LOOT: u16 = 3; // V14
pub const VEH_NOISE: u16 = 3; // V08, V16
pub const VEH_PATROL: u16 = 19; // vehicle patrol autodrive UI and start_vehicle_patrol
pub const VEH_REVERSE_STEER: u16 = 19; // BN vehicle::turn reverses steering when velocity < 0
pub const VEH_RACK: u16 = 3; // V10
pub const VEH_SHOVE: u16 = 3; // V08, V13
pub const VEH_TOW: u16 = 3; // V04
pub const VEH_TRACKING: u16 = OPEN; // #247 remember the vehicle on the overmap
pub const VEH_TURRET_AUTO: u16 = 3; // V03
pub const VEH_TURRET_AUTO_ATTITUDE: u16 = OPEN; // #617 auto turrets use World::monster_attitude (NETHER_ATTENTION)
pub const VEH_TURRET_MANUAL: u16 = 3; // V03
pub const VEH_WATERCRAFT: u16 = 3; // V07
pub const VEH_WATER_START: u16 = 28; // starting.rs: require is_in_water for water spawns
pub const VEH_WATER_START_DEEP: u16 = 30; // starting.rs: prefer deep, fully submerged hulls over marsh puddles
pub const VEH_WIND_ENGINE: u16 = 28; // WIND_POWERED sails operate without liquid fuel
pub const VEH_BRAKE_HOLD: u16 = 63; // BN brake_hold parking brake toggle and parked drag
pub const VEH_ENGINE_TOGGLE: u16 = 66; // individual engine on/off toggle (#247)
pub const VEH_WORKSHOP: u16 = 3; // V09, V11
pub const SMASH_SOUNDS: u16 = 3; // the sound of a blow, and one on a solid tile
pub const LOST_WORK_ASKS: u16 = 11; // and so do books, lessons, the starter and the winch
pub const WAIT_ASKS: u16 = 3; // a disturbed wait asks whether to stop
pub const WORK_ASKS: u16 = 3; // and so does other disturbed work
pub const WORK_SPOTS: u16 = 4; // work stops at a new enemy in sight, however far
pub const WORN_GUN: u16 = 49; // firing.rs, ammunition.rs: allow firing and reloading worn WORN_GUN gear (#227)
pub const WAIT_DANGER_INTERRUPT: u16 = 3; // LP-BUG-06
pub const W_ALARM: u16 = 3; // W18
pub const W_ATLAS: u16 = 3; // W08
pub const W_CARGO_SHIP_HEADING: u16 = 43; // #442 align floating_cargo_ship_* cargo_ship with its three overmap markers
pub const W_CENTRAL_LAB: u16 = 5; // lab.lua, setmap bash of lab_central_core.json
pub const W_CODEX_MAPGEN_FIXES: u16 = 42; // #424, #428, #429, #430, #431, #434, #436, #448
pub const W_CODEX_MAPGEN_B2: u16 = 43; // #438, #447, #449
pub const W_CODEX_MAPGEN_W2_B1: u16 = 47; // #457, #458, #459, #470, #471, #472, #473, #474, #483, #486
pub const W_CODEX_MAPGEN_W2_B2: u16 = 48; // #462, #466, #475, #476, #479, #480
pub const W_ANTS_LINEAR_MAPGEN: u16 = 51; // resolve linear ants_*/acid_ants_* shapes to ants.json templates (#516)
pub const W_CLEAR_STAIRS: u16 = 12; // Starting gear that finds no room goes along to the lab
pub const W_CONSOLE_ACTIONS: u16 = 3; // W13, W21
pub const W_CONSOLE_CORE_FRAME: u16 = 3; // W13
pub const W_CONSOLE_CORE_HACKING: u16 = 3; // W13
pub const W_CRATER_HIGHWAY_MAPGEN: u16 = 30; // crater, hiway_ns, hiway_ew builtin mapgens (#272)
pub const W_COOKOFF: u16 = 3; // W12
pub const W_DIG: u16 = 3; // W04
pub const W_EMIT: u16 = 3; // W19
pub const W_EXTRAS_CORE: u16 = 3; // W11
pub const W_EXTRAS_NATURE: u16 = 3; // W11
pub const W_EXTRAS_WRECKS: u16 = 3; // W11
pub const W_COMPANION_WATER_REACH: u16 = 41; // require open walkable path for companion water (#356)
pub const W_FIRE_FUEL: u16 = 3; // W12
pub const W_FLOATING_CARGO_SHIP: u16 = 32; // 3x1 multi-deck floating cargo ship vehicle and lake special
pub const W_FLUID_FIXTURES: u16 = 3; // W15
pub const W_FLUID_NETWORK: u16 = 3; // W15
pub const W_FORAGE: u16 = 3; // W03, W20
pub const W_HACKING: u16 = 3; // W06, W14
pub const W_HOSTILE_STAIRS_ON_FOOT: u16 = 40; // push past hostile NPC/monster blocking stairs on foot (#386)
pub const W_UNVISITED_STAIR_PUSH: u16 = 56; // draw unvisited floors before checking offset stair push prompt (#468)
pub const W_HIVE_MAPGEN: u16 = 28; // Wave 28 mapgen: hive builtin, gunshow palettes, wasp/stream chunks
pub const W_INTERIOR: u16 = 3; // W02
pub const W_LAB_NEIGHBORS: u16 = 9; // lab.lua, the rooms beside a sewer, slime pit or ant hill
pub const W_SECURITY_FLOOR: u16 = 36; // draw lab_security_z-1/-2/-4 via security_floor in scenario_tile (#345)
pub const W_LEDGES: u16 = 3; // W17
pub const W_LEDGE_UNVISITED: u16 = 35; // draw unvisited lower floors before ledge climb/leap checks (#346)
pub const W_LOCKS: u16 = 3; // W01, W06
pub const W_MACHINES: u16 = 3; // W02
pub const W_MAPGEN_LEVELS: u16 = 3; // W09
pub const W_MAPGEN_RULES: u16 = 3; // W09
pub const W_NEIGHBOR_ROTATION: u16 = 37; // rotate nested neighbor checks into unrotated record frame (#373)
pub const W_MAPGEN_VEHICLES: u16 = 3; // W09
pub const W_NANOFAB_LIQUID: u16 = 27; // iexamine::nanofab liquid_handler container selection
pub const W_OFFSCREEN_NATIVE_DIST: u16 = 38; // rank native offscreen areas by map origin distance (#374)
pub const W_OPEN_VIEW: u16 = 3; // W10
pub const W_VEHICLE_OPENINGS: u16 = 27; // map::supports_above veh_at(p) in floor openings
pub const W_VEHICLE_HULL_MEM: u16 = 28; // clear moved vehicle ghost memory behind bulkheads
pub const W_VEHICLE_TRANSFER_MEM: u16 = 32; // clear departed vehicle ghost memory across zone/Z transfers (#290)
pub const W_OPENINGS_LIGHT: u16 = 28; // float LightMap for floor openings
pub const W_SRCF_ELEVATOR_UNVISITED: u16 = 33; // draw unvisited z=-2 floor and bridge solid shaft levels for srcf_elevator (#337)
pub const W_SRCF_ELEVATOR_SOLID_INTERMEDIATE: u16 = 44; // skip unwalkable intermediate elevator floors (#432)
pub const W_SRCF_NEIGHBOR_CONTROL: u16 = 54; // find and prepare sarcophagus elevator controls in adjacent 120x120 area (#507)
pub const W_PAYMENT: u16 = 3; // W07
pub const W_VENDING_EMPTY_WRAPPERS: u16 = 45; // hide $0.00 empty unpacked wrappers in vending_stock (#343)
pub const W_CHART_DEPTH: u16 = 49; // record z on underground charts and match linear OterMatch::Type shapes (#464)
pub const W_CLI_SCENARIO_MAP_START: u16 = 61; // enable map_start when CLI --campaign passes --scenario (#535)
pub const W_START_SKIP_ROOF: u16 = 64; // skip _roof tiles for non-roof start targets when non-roof matches exist (#545)
pub const W_START_DEFAULT_OTER_FALLBACK: u16 = 67; // fall back from missing "field" start target to regional default_oter (#548)
pub const W_NERVE_CLUSTER: u16 = 3; // iexamine::migo_nerve_cluster
pub const W_PORTAL: u16 = 5; // iexamine::dimensional_portal
pub const W_PORTAL_SPENT_FUSE: u16 = 52; // drop consumed portal bomb fuse immediately (#367)
pub const W_SHARED_VARIABLES: u16 = 4; // talk_effect_t, of missions too
pub const W_NECROPOLIS_CLEARANCE: u16 = 55; // CPT/SFC clearance works in standard games too (#482)
pub const W_RESCUE_CARRIER: u16 = 62; // track fresh-campaign rescued animals in physical carriers (#332)
pub const W_WASH_HEAT: u16 = 4; // plumbing.finish_wash, set_part_temp_btu
pub const W_TEMPLE: u16 = 3; // W02, W21
pub const W_TRIFFID_HEART_COLLAPSE: u16 = 54; // schedule RootsDie 10m after killing triffid heart (#485)
pub const W_TRIFFID_HEART_NOTICE: u16 = 61; // #485 triffid heart crumble notice + destroys_triffid_grove stat
pub const W_SCOUTED_PRUNE: u16 = 34; // prune orphaned scouted edge memory when empty air floors are dropped (#339)
pub const W_SPAWN_NO_FLOOR: u16 = 41; // keep non-flying generated monsters off NO_FLOOR and behind walls (#396)
pub const W_MONSTER_SIGHT_SHADOWCAST: u16 = 42; // match can_see_monster to gaze shadowcast and clairvoyance (#363)
pub const W_DECK_OPENING_BROKEN_FLOOR: u16 = 42; // show floor below broken upper-deck floor parts (trip.rs)
pub const W_WORKSITE_LOGGING: u16 = 3; // W05
pub const W_WORKSITE_MENU: u16 = 3; // W05
pub const ZOMBIE_THRALLS: u16 = 3; // A06
pub const W_NATIVE_LEGACY_BASEMENT: u16 = 43; // one-way native ascent from basements below house_31/house_32 (#433)
pub const W_NATIVE_MANHOLE_LADDER: u16 = 43; // native t_ladder_up lifts closed t_manhole_cover above it (#423)
pub const W_NEUTRAL_STAIR_PUSH: u16 = 57; // push past neutral non-following monsters on stairs (#481)
pub const W_SWIM_UP_WATER_CUBE: u16 = 47; // native swim up from WATER_CUBE to WATER_CUBE/DEEP_WATER (#412)
pub const W_UNPAIRED_STAIR_ONE_WAY: u16 = 60; // confirm one-way travel across unpaired native stairs/ladders (#477)
pub const W_MICROLAB_CONNECTOR_ROTATION: u16 = 52; // rotate microlab_generic_surface_connector to match surface entrance (#506)
pub const W_SUBMERGED_BEDS: u16 = 54; // mobility.rs, settlement.rs, floors.rs: treat BN stubbed bed terrains as WATER_CUBE / SALT_WATER (#489, #490)
pub const W_QUICK_RELOAD_COST: u16 = OPEN; // #587 quick reload uses gun reload_time and reload skills
