#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "catalua.h"
#    include "catalua/catalua_impl.h"
#    include "catalua_sol.h"
#    include "game.h"
#    include "init.h"
#    include "math/rng_scope.h"
#    include "monster.h"
#    include "native_saves.h"
#    include "type_id.h"
#    include "worldfactory.h"

#    include <algorithm>
#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

const auto rpg_keys =
    {"rpg_level",        "rpg_exp",          "rpg_xp_to_next_level", "rpg_max_traits",
     "rpg_num_traits",   "rpg_stat_points",  "rpg_assigned_str",     "rpg_assigned_dex",
     "rpg_assigned_int", "rpg_assigned_per", "rpg_level_scaling"};

auto dump(const std::string& stage) -> void {
    for (const auto* key : rpg_keys) {
        WARN(stage << " " << key << " = '" << get_avatar().get_value(key) << "'");
    }
}

/// Save the levels of the RPG mod, plain character variables and values in the mod storage, so
/// that CRT can import them. The levels come from the hooks of the mod itself: it starts them at
/// the load of a game and adds experience when the survivor kills a monster. The mod storage
/// values are written by the case, to show the file format. Run with --mods=rpg_system.
TEST_CASE_METHOD(native_saves, "rusty_twilight_lua_state", "[.][crt_native_lua_state]") {
    const auto& mods = world_generator->active_world->info->active_mod_order;
    REQUIRE(std::ranges::contains(mods, mod_id("rpg_system")));
    prepare("CRT Levels");
    set_time(calendar::turn_zero + 12_hours + 100_turns);
    use_real_mapgen();
    const auto roll = rng_scope{2654435761U};
    auto& who = get_avatar();
    who.unset_mutation(trait_id("DEBUG_STORAGE"));
    auto& state = *DynamicDataLoader::get_instance().lua;
    cata::run_on_game_load_hooks(state);
    dump("start");
    CHECK(who.get_value("rpg_level") == "0");
    CHECK(who.get_value("rpg_exp") == "0");
    capture("start");

    const auto kill = [&](const std::string& type, const int count) {
        for (auto i = 0; i < count; ++i) {
            auto& victim = spawn_test_monster(type, who.bub_pos() + point(2, 2));
            WARN("kill " << type << " hp max " << victim.get_hp_max());
            victim.die(&who);
            g->cleanup_dead();
        }
        dump("after " + std::to_string(count) + " " + type);
    };
    kill("mon_zombie", 1);
    capture("one_kill");
    kill("mon_zombie_hulk", 15);
    capture("leveled");

    who.set_value("crt_probe_var", "plain 값");
    who.set_value("npctalk_var_crt_probe", "dialogue");
    auto storage = state.lua.safe_script(
        R"(
            local s = game.mod_storage["rpg_system"]
            s.crt_text = "text 글"
            s.crt_integer = 7
            s.crt_fraction = 2.5
            s.crt_flag = true
            s.crt_nested = { list = { 10, 20, 30 }, inner = { name = "deep" } }
            game.mod_storage["test_data"].crt_other = "from another mod"
        )");
    REQUIRE(storage.valid());
    capture("stored");
}

} // namespace
#endif
