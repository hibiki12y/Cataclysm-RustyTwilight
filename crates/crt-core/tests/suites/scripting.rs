//! Lua: everything that needs the feature lua. Each file starts with #![cfg(feature = "lua")].
//! One entry per file of tests/, in alphabetical order.

#[path = "../lua.rs"]
mod lua;
#[path = "../lua_ai.rs"]
mod lua_ai;
#[path = "../lua_callbacks.rs"]
mod lua_callbacks;
#[path = "../lua_civilians.rs"]
mod lua_civilians;
#[path = "../lua_creature_hooks.rs"]
mod lua_creature_hooks;
#[path = "../lua_data_tables.rs"]
mod lua_data_tables;
#[path = "../lua_devices.rs"]
mod lua_devices;
#[path = "../lua_drones.rs"]
mod lua_drones;
#[path = "../lua_ebook.rs"]
mod lua_ebook;
#[path = "../lua_examine.rs"]
mod lua_examine;
#[path = "../lua_hooks.rs"]
mod lua_hooks;
#[path = "../lua_item_use.rs"]
mod lua_item_use;
#[path = "../lua_mapgen.rs"]
mod lua_mapgen;
#[path = "../lua_mapgen_run.rs"]
mod lua_mapgen_run;
#[path = "../lua_progress.rs"]
mod lua_progress;
#[path = "../lua_remote.rs"]
mod lua_remote;
#[path = "../lua_rpg.rs"]
mod lua_rpg;
