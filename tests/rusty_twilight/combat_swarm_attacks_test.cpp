#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "../map_helpers.h"
#    include "avatar.h"
#    include "calendar.h"
#    include "effect.h"
#    include "event/kill_tracker.h"
#    include "game.h"
#    include "item.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "monattack.h"
#    include "monster.h"
#    include "morale_types.h"
#    include "native_saves.h"
#    include "type_id.h"

#    include <map>
#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// An open floor of 25 by 25 tiles around the survivor, so that no wall limits new monsters.
auto arena(const native_saves& saves) -> void {
    disable_mapgen = true;
    saves.prepare("CRT Swarm");
    set_time(calendar::turn_zero + 100_days + 12_hours);
    use_real_mapgen();
    auto& who = get_avatar();
    who.unset_mutation(trait_id("DEBUG_STORAGE"));
    for (auto y = -12; y <= 12; ++y) {
        for (auto x = -12; x <= 12; ++x) {
            const auto p = who.bub_pos() + point(x, y);
            get_map().ter_set(p, ter_id("t_dirt"));
            get_map().furn_set(p, furn_id("f_null"));
            get_map().i_clear(p);
        }
    }
    who.set_all_parts_hp_to_max();
    who.set_moves(0);
    get_map().build_map_cache(who.bub_pos().z());
}

auto spawn(const std::string& id, const point& offset) -> monster& {
    auto* const mon = g->place_critter_at(mtype_id(id), get_avatar().bub_pos() + offset);
    REQUIRE(mon != nullptr);
    mon->set_moves(100);
    return *mon;
}

auto at(const tripoint_bub_ms& p) -> std::string {
    const auto d = p - get_avatar().bub_pos();
    return "(" + std::to_string(d.x()) + "," + std::to_string(d.y()) + ")";
}

/// Every living monster and every item near the survivor, as offsets from him.
auto census(const std::string& when) -> void {
    auto text = std::string{};
    for (monster& m : g->all_monsters()) {
        if (m.is_dead()) { continue; }
        text += m.type->id.str() + at(m.bub_pos()) + " hp " + std::to_string(m.get_hp()) + " speed "
              + std::to_string(m.get_speed_base()) + " friendly " + std::to_string(m.friendly)
              + " moves " + std::to_string(m.get_moves());
        for (const auto* effect : {"ai_controlled", "slimed"}) {
            const auto id = efftype_id(effect);
            if (m.has_effect(id)) {
                text += " " + std::string(effect) + " "
                      + std::to_string(to_turns<int>(m.get_effect_dur(id))) + " turns";
            }
        }
        text += "; ";
    }
    for (const auto& p : get_map().points_in_radius(get_avatar().bub_pos(), 12)) {
        for (const auto* it : get_map().i_at(p)) {
            text +=
                "item " + it->typeId().str() + at(p) + " x" + std::to_string(it->count()) + "; ";
        }
    }
    WARN(when << ": " << text);
}

auto brood(const std::string& id) -> int {
    auto n = 0;
    for (monster& m : g->all_monsters()) { n += !m.is_dead() && m.type->id == mtype_id(id); }
    return n;
}

/// Measure the attacks of BN that add, merge or change creatures: blobs, ant queen, leech plants,
/// dermatik, rat king, slimespring and meat absorption. The stages hold the monsters before and
/// after, so CRT can import and compare the births and health. A pinned seed fixes the draws.
TEST_CASE_METHOD(
    native_saves, "rusty_twilight_combat_swarm_attacks", "[.][crt_native_combat_swarm_attacks]") {
    const auto roll = rng_scope{2654435761U};

    // A blob with speed above 85 splits off a small blob into the first free neighbor.
    for (const auto* id : {"mon_blob_large", "mon_blob"}) {
        arena(*this);
        auto& big = spawn(id, point(5, 0));
        if (std::string(id) == "mon_blob") { big.set_speed_base(86); }
        const auto stem = std::string("split_") + id;
        census(stem + "_before");
        capture(stem + "_before");
        auto uses = 0;
        while (brood("mon_blob_small") == 0 && uses < 100) {
            big.set_moves(100);
            CHECK(mattack::formblob(&big));
            ++uses;
        }
        census(stem + "_after uses " + std::to_string(uses));
        capture(stem + "_after");
    }
    {
        arena(*this);
        auto& big = spawn("mon_blob", point(5, 0));
        big.set_speed_base(85);
        for (auto i = 0; i < 200; ++i) {
            big.set_moves(100);
            mattack::formblob(&big);
        }
        census("split_speed_85_after_200_uses");
    }

    // Blob neighbors each take 5 speed; they and the giver change their kind.
    arena(*this);
    {
        auto& giver = spawn("mon_blob_large", point(5, 0));
        giver.set_speed_base(75);
        auto& small = spawn("mon_blob_small", point(4, -1));
        small.set_speed_base(55);
        small.set_hp(10);
        auto& middle = spawn("mon_blob", point(6, 1));
        middle.set_speed_base(75);
        middle.set_hp(20);
        census("feed_before");
        capture("feed_before");
        giver.set_moves(100);
        CHECK(mattack::formblob(&giver));
        census("feed_after");
        capture("feed_after");
    }
    {
        arena(*this);
        auto& giver = spawn("mon_blob", point(5, 0));
        giver.set_speed_base(40);
        auto& small = spawn("mon_blob_small", point(6, 0));
        giver.set_moves(100);
        mattack::formblob(&giver);
        census("feed_from_speed_40 small speed " + std::to_string(small.get_speed_base()));
    }

    // A hurt brain blob heals by the speed of the neighbor, which dies.
    for (const auto hp : {199, 200}) {
        arena(*this);
        auto& giver = spawn("mon_blob", point(5, 0));
        auto& brain = spawn("mon_blob_brain", point(6, 0));
        brain.set_hp(hp);
        giver.set_moves(100);
        mattack::formblob(&giver);
        g->cleanup_dead();
        census("brain_fed from hp " + std::to_string(hp) + " brain max "
               + std::to_string(brain.get_hp_max()));
    }

    // Flesh neighbors become blobs that are allies of the attacker.
    for (const auto* id : {"mon_squirrel", "mon_dog", "mon_zombie", "mon_moose", "mon_horse"}) {
        arena(*this);
        auto& giver = spawn("mon_blob", point(5, 0));
        auto& prey = spawn(id, point(6, 0));
        prey.set_hp(1);
        const auto size = static_cast<int>(prey.get_size());
        const auto stem = std::string("blobify_") + id;
        census(stem + "_before size " + std::to_string(size));
        capture(stem + "_before");
        auto uses = 0;
        while (!prey.is_dead() && (prey.friendly == 0 && prey.type->id == mtype_id(id))
               && !prey.has_effect(efftype_id("slimed")) && uses < 20) {
            giver.set_moves(100);
            mattack::formblob(&giver);
            ++uses;
        }
        g->cleanup_dead();
        census(stem + "_after uses " + std::to_string(uses));
        capture(stem + "_after");
    }

    // The survivor next to a blob is covered with slime.
    arena(*this);
    {
        auto& blob = spawn("mon_blob", point(1, 0));
        CHECK(mattack::formblob(&blob));
        auto& who = get_avatar();
        WARN("slimed " << to_turns<int>(who.get_effect_dur(efftype_id("slimed")))
                       << " turns from a blob with hp " << blob.get_hp() << " moves "
                       << blob.get_moves());
        census("slime_after");
        capture("slime_after");
    }

    // The brain blob sends a third of its blobs to guard posts and the rest to the survivor.
    arena(*this);
    {
        auto& brain = spawn("mon_blob_brain", point(8, 0));
        auto blobs = std::vector<monster*>{};
        for (auto i = 0; i < 7; ++i) { blobs.push_back(&spawn("mon_blob", point(-6 + 2 * i, 8))); }
        census("call_before");
        capture("call_before");
        CHECK(mattack::callblobs(&brain));
        for (auto i = 0; i < 7; ++i) {
            WARN("blob " << i << " at " << at(blobs[i]->bub_pos()) << " destination "
                         << at(blobs[i]->move_target()) << " ai_controlled "
                         << to_turns<int>(blobs[i]->get_effect_dur(efftype_id("ai_controlled"))));
        }
        WARN("brain moves after callblobs " << brain.get_moves());
        census("call_after");
        capture("call_after");
        brain.set_hp(0);
        brain.die(&get_avatar());
        g->cleanup_dead();
        census("brain_dead");
        WARN("kills of mon_blob_brain "
             << g->get_kill_tracker().kill_count(mtype_id("mon_blob_brain")));
        capture("brain_dead");
    }

    // Slimespring: a morale boost for a sad survivor, and cleaning of bites and bleeding.
    arena(*this);
    {
        auto& who = get_avatar();
        auto& slime = spawn("mon_player_blob", point(2, 0));
        who.add_morale(morale_type("morale_feeling_bad"), -20, -20);
        who.add_effect(efftype_id("bleed"), 1_hours, bodypart_str_id("torso"));
        who.add_effect(efftype_id("bite"), 1_hours, bodypart_str_id("torso"));
        WARN("spring_before morale " << who.get_morale_level());
        capture("spring_before");
        for (auto use = 1; use <= 8; ++use) {
            CHECK(mattack::slimespring(&slime));
            WARN("slimespring use "
                 << use << " morale " << who.get_morale_level() << " bleed "
                 << who.has_effect(efftype_id("bleed")) << " bite "
                 << who.has_effect(efftype_id("bite")) << " moves " << slime.get_moves());
        }
        capture("spring_after");
    }

    // Meat absorption heals by one hundredth of the milliliters eaten.
    for (const auto* id : {"mon_fleshy_shambler", "mon_flesh_golem"}) {
        arena(*this);
        auto& eater = spawn(id, point(5, 0));
        eater.set_hp(20);
        get_map().add_item_or_charges(
            eater.bub_pos() + point_east, item::spawn("meat", calendar::turn, 30));
        const auto stem = std::string("absorb_") + id;
        census(stem + "_before volume " + std::to_string(units::to_milliliter(eater.get_volume()))
               + " ml");
        capture(stem + "_before");
        for (auto use = 1; use <= 4; ++use) {
            eater.set_moves(100);
            const auto result = mattack::absorb_meat(&eater);
            census(stem + " use " + std::to_string(use) + " returned " + std::to_string(result));
        }
        capture(stem + "_after");
    }

    // The ant queen lays an egg under herself, hatches neighbor eggs and feeds young ants.
    for (const auto* id : {"mon_ant_queen", "mon_ant_acid_queen"}) {
        arena(*this);
        auto& queen = spawn(id, point(5, 0));
        const auto stem = std::string(id);
        census(stem + "_before");
        capture(stem + "_before");
        for (auto use = 1; use <= 2; ++use) {
            queen.set_moves(100);
            CHECK(mattack::antqueen(&queen));
            census(stem + " lay " + std::to_string(use));
        }
        capture(stem + "_laid");
        get_map().spawn_item(queen.bub_pos() + point_east, "ant_egg", 2);
        get_map().spawn_item(queen.bub_pos() + point_south, "ant_egg", 1);
        census(stem + "_eggs");
        capture(stem + "_eggs");
        queen.set_moves(100);
        CHECK(mattack::antqueen(&queen));
        census(stem + "_hatched");
        capture(stem + "_hatched");
    }
    arena(*this);
    {
        auto& queen = spawn("mon_ant_queen", point(5, 0));
        auto& ant = spawn("mon_ant", point(6, 0));
        ant.set_hp(10);
        census("feed_ant_before");
        capture("feed_ant_before");
        CHECK(mattack::antqueen(&queen));
        census("feed_ant_after");
        capture("feed_ant_after");
    }

    // A leech blossom (queen) seeds drones and runners and can turn into a stalk.
    arena(*this);
    {
        auto& blossom = spawn("mon_leech_blossom", point(6, 0));
        census("blossom_before");
        capture("blossom_before");
        auto uses = 0;
        while (blossom.type->id == mtype_id("mon_leech_blossom") && uses < 40) {
            blossom.set_moves(100);
            const auto result = mattack::leech_spawner(&blossom);
            ++uses;
            WARN("blossom use " << uses << " returned " << result << " drones "
                                << brood("mon_leech_root_drone") << " runners "
                                << brood("mon_leech_root_runner") << " moves "
                                << blossom.get_moves());
            if (!result) { break; }
        }
        census("blossom_after");
        capture("blossom_after");
    }
    // With room again after each use, the queen changes into a stalk at some birth.
    arena(*this);
    {
        auto& blossom = spawn("mon_leech_blossom", point(6, 0));
        auto births = 0;
        auto uses = 0;
        auto sizes = std::string{};
        while (blossom.type->id == mtype_id("mon_leech_blossom") && uses < 200) {
            blossom.set_moves(100);
            mattack::leech_spawner(&blossom);
            ++uses;
            const auto made = brood("mon_leech_root_drone") + brood("mon_leech_root_runner");
            births += made;
            sizes += std::to_string(made) + " ";
            for (monster& m : g->all_monsters()) {
                if (&m != &blossom) { m.die(nullptr); }
            }
            g->cleanup_dead();
        }
        WARN("queen poly after uses "
             << uses << " births " << births << " per use " << sizes << "kind "
             << blossom.type->id.str() << " hp " << blossom.get_hp() << " moves "
             << blossom.get_moves());
    }
    // More than 30 mobile leech plants stop new ones.
    for (const auto allies : {30, 31}) {
        arena(*this);
        auto& blossom = spawn("mon_leech_blossom", point(6, 0));
        for (auto i = 0; i < allies; ++i) {
            spawn("mon_leech_root_drone", point(-12 + i % 16, 6 + i / 16));
        }
        const auto result = mattack::leech_spawner(&blossom);
        const auto made = brood("mon_leech_root_drone") + brood("mon_leech_root_runner") - allies;
        WARN("leech allies " << allies << " returned " << result << " born " << made);
        if (allies == 31) { capture("leech_cap"); }
    }
    for (const auto target : {false, true}) {
        arena(*this);
        auto& pod = spawn("mon_leech_pod_cluster", point(1, 0));
        if (target) {
            pod.anger = 100;
            pod.set_dest(get_avatar().bub_pos());
        }
        const auto result = mattack::leech_spawner(&pod);
        g->cleanup_dead();
        census("pod with target " + std::to_string(target) + " returned " + std::to_string(result));
        if (target) { capture("pod_after"); }
    }
    for (const auto queen : {false, true}) {
        arena(*this);
        auto& stalk = spawn("mon_leech_stalk", point(5, 0));
        stalk.set_hp(7);
        if (queen) { spawn("mon_leech_blossom", point(-5, 0)); }
        const auto stem = std::string(queen ? "evolve_with_queen" : "evolve_alone");
        census(stem + "_before");
        capture(stem + "_before");
        CHECK(mattack::mon_leech_evolution(&stalk));
        census(stem + "_after");
        capture(stem + "_after");
    }

    // Dermatik: dodge, swat, armor or an implanted egg on one body part.
    arena(*this);
    {
        auto& who = get_avatar();
        auto& bug = spawn("mon_dermatik", point(1, 0));
        bug.anger = 100;
        bug.set_dest(who.bub_pos());
        census("dermatik_before");
        capture("dermatik_before");
        auto uses = 0;
        while (!who.has_effect(efftype_id("dermatik")) && uses < 200) {
            bug.set_moves(100);
            bug.set_dest(who.bub_pos());
            const auto result = mattack::dermatik(&bug);
            ++uses;
            WARN("dermatik use " << uses << " returned " << result << " moves " << bug.get_moves()
                                 << " hp " << bug.get_hp() << " at " << at(bug.bub_pos()));
            bug.setpos(who.bub_pos() + point_east);
        }
        for (const auto& bp : who.get_all_body_parts()) {
            if (who.has_effect(efftype_id("dermatik"), bp.id())) {
                WARN(
                    "eggs in " << bp.id().str() << " duration "
                               << to_turns<int>(who.get_effect_dur(efftype_id("dermatik"), bp.id()))
                               << " turns");
            }
        }
        capture("dermatik_after");
    }

    // The outcomes of many dermatik attacks, told apart by the moves they cost.
    for (const auto* worn : {"", "jacket_leather"}) {
        arena(*this);
        auto& who = get_avatar();
        who.worn.clear();
        if (std::string(worn) != "") { REQUIRE_FALSE(who.wear_item(item::spawn(worn), false)); }
        auto& bug = spawn("mon_dermatik", point(1, 0));
        auto outcomes = std::map<std::string, int>{};
        auto parts = std::map<std::string, int>{};
        for (auto i = 0; i < 1000; ++i) {
            who.clear_effects();
            bug.clear_effects();
            bug.setpos(who.bub_pos() + point_east);
            bug.set_hp(bug.get_hp_max());
            bug.anger = 100;
            bug.set_dest(who.bub_pos());
            bug.set_moves(100);
            const auto result = mattack::dermatik(&bug);
            auto eggs = false;
            for (const auto& bp : who.get_all_body_parts()) {
                if (who.has_effect(efftype_id("dermatik"), bp.id())) {
                    eggs = true;
                    parts[bp.id().str()]++;
                }
            }
            outcomes
                ["returned " + std::to_string(result) + " moves " + std::to_string(bug.get_moves())
                 + " eggs " + std::to_string(eggs) + " bug hp " + std::to_string(bug.get_hp())]++;
        }
        auto text = std::string{};
        for (const auto& [key, n] : outcomes) { text += key + " x" + std::to_string(n) + "; "; }
        for (const auto& [key, n] : parts) { text += key + " x" + std::to_string(n) + "; "; }
        WARN("1000 dermatik attacks, worn '" << worn << "', unskilled survivor: " << text);
    }

    // The rat king curses the survivor within 10 tiles.
    for (const auto distance : {10, 11}) {
        arena(*this);
        auto& who = get_avatar();
        who.remove_effect(efftype_id("rat"));
        auto& king = spawn("mon_rat_king", point(distance, 0));
        const auto result = mattack::ratking(&king);
        WARN("ratking at " << distance << " returned " << result << " rat "
                           << to_turns<int>(who.get_effect_dur(efftype_id("rat")))
                           << " turns moves " << king.get_moves());
        if (distance == 10) { capture("rat_after"); }
    }
}

} // namespace
#endif
