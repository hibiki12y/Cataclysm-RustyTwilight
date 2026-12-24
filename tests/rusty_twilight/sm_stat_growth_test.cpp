#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "../options_helpers.h"
#    include "avatar.h"
#    include "calendar.h"
#    include "character_stat.h"
#    include "event/kill_tracker.h"
#    include "game.h"
#    include "monster.h"
#    include "mtype.h"
#    include "native_saves.h"
#    include "type_id.h"

#    include <filesystem>
#    include <fstream>
#    include <map>
#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

auto report(const std::string& when) -> void {
    auto& who = get_avatar();
    WARN(when << ": kill_xp " << who.kill_xp() << " free points " << who.free_upgrade_points()
              << " next point in " << who.kill_xp_for_next_point() << " str " << who.get_str_base()
              << " dex " << who.get_dex_base() << " int " << who.get_int_base() << " per "
              << who.get_per_base() << " torso hp " << who.get_part_hp_cur(bodypart_id("torso"))
              << "/" << who.get_part_hp_max(bodypart_id("torso")));
}

/// Set the kill counts of the survivor, so that the experience has an exact value.
auto kills(const int zombies, const int people) -> void {
    auto counts = std::map<mtype_id, int>{};
    counts[mtype_id("mon_zombie")] = zombies;
    g->get_kill_tracker().reset(counts, std::vector<std::string>(people, "Someone"));
}

/// Turn on Stats Through Kills, earn experience and spend points. The stages hold the kill counts
/// and the used points. The mod list of each stage names the mod, as a real world of it does.
TEST_CASE_METHOD(native_saves, "rusty_twilight_stat_growth", "[.][crt_native_stat_growth]") {
    const auto enabled = override_option("STATS_THROUGH_KILLS", "true");
    prepare("CRT Growth");
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& who = get_avatar();
    who.unset_mutation(trait_id("DEBUG_STORAGE"));
    who.set_all_parts_hp_to_max();
    const auto save_stage = [&](const std::string& stage) {
        report(stage);
        capture(stage);
        const auto file = std::filesystem::path(PATH_INFO::user_dir()) / stage / "mods.json";
        auto out = std::ofstream(file, std::ios::trunc);
        out << R"(["bn","test_data","stats_through_kills"])";
    };
    for (const auto* id : {"mon_zombie", "mon_zombie_hulk"}) {
        const auto& type = mtype_id(id).obj();
        WARN(
            id << " difficulty " << type.difficulty << " difficulty_base " << type.difficulty_base);
    }
    report("start");

    // A real kill gives difficulty + difficulty_base.
    auto* const victim =
        g->place_critter_at(mtype_id("mon_zombie_hulk"), who.bub_pos() + point(2, 0));
    REQUIRE(victim != nullptr);
    victim->die(&who);
    g->cleanup_dead();
    save_stage("one_hulk");

    const auto each =
        mtype_id("mon_zombie").obj().difficulty + mtype_id("mon_zombie").obj().difficulty_base;
    REQUIRE(each > 0);
    for (const auto goal : {400, 1600, 3600}) {
        kills((goal - 1) / each, 0);
        report("below " + std::to_string(goal));
        kills((goal + each - 1) / each, 0);
        report("at least " + std::to_string(goal));
    }
    kills(0, 39);
    report("39 people");
    kills(0, 40);
    report("40 people");

    // Three points: 3600 experience or more.
    kills((3600 + each - 1) / each, 2);
    save_stage("earned");
    who.upgrade_stat(character_stat::STRENGTH);
    report("after strength");
    who.upgrade_stat(character_stat::DEXTERITY);
    report("after dexterity");
    save_stage("spent_two");
    who.set_all_parts_hp_to_max();
    who.upgrade_stat(character_stat::STRENGTH);
    CHECK(who.free_upgrade_points() == 0);
    save_stage("spent_all");
    who.upgrade_stat(character_stat::PERCEPTION);
    who.upgrade_stat(character_stat::INTELLIGENCE);
    save_stage("overspent");
}

} // namespace
#endif
