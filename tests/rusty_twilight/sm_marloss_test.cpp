#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "../options_helpers.h"
#    include "addiction.h"
#    include "avatar.h"
#    include "calendar.h"
#    include "effect.h"
#    include "game.h"
#    include "iexamine.h"
#    include "item.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "morale_types.h"
#    include "mutation.h"
#    include "native_saves.h"
#    include "type_id.h"

#    include <algorithm>
#    include <iostream>
#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

auto show(const std::string& stage) -> void {
    auto& who = get_avatar();
    auto& here = get_map();
    std::cout << "MEASURE marloss " << stage << " traits";
    auto traits = std::vector<std::string>{};
    for (const auto& trait : who.get_mutations()) { traits.push_back(trait.str()); }
    std::ranges::sort(traits);
    for (const auto& trait : traits) { std::cout << " " << trait; }
    std::cout << " addiction R "
              << who.addiction_level(addiction_id_from_legacy(add_type::MARLOSS_R)) << " B "
              << who.addiction_level(addiction_id_from_legacy(add_type::MARLOSS_B)) << " Y "
              << who.addiction_level(addiction_id_from_legacy(add_type::MARLOSS_Y))
              << " morale_marloss " << who.get_morale(MORALE_MARLOSS) << " pain " << who.get_pain()
              << " pkill " << who.get_painkiller() << " stim " << who.get_stim() << " kcal "
              << who.get_stored_kcal() << "/" << who.max_stored_kcal() << " thirst "
              << who.get_thirst() << " fatigue " << who.get_fatigue() << " healthy_mod "
              << who.get_healthy_mod() << " hp_torso " << who.get_part_hp_cur(bodypart_id("torso"))
              << " rad " << who.get_rad() << " ter " << here.ter(who.bub_pos()).id().str()
              << " effects";
    for (const auto& [id, parts] : who.get_effects()) {
        for (const auto& [bp, e] : parts) {
            if (e.is_removed()) { continue; }
            std::cout << " " << id.str() << "(dur " << to_turns<int>(e.get_duration()) << ", int "
                      << e.get_intensity() << ")";
        }
    }
    std::cout << std::endl;
}

auto plain_body() -> void {
    auto& who = get_avatar();
    for (auto pass = 0; pass < 2; ++pass) {
        who.clear_effects();
        who.process_effects();
    }
    who.clear_mutations();
    who.clear_morale();
    who.addictions.clear();
    who.set_pain(0);
    who.set_painkiller(0);
    who.set_stim(0);
    who.set_rad(0);
    who.set_thirst(0);
    who.set_fatigue(0);
    who.set_healthy_mod(0);
    who.set_stored_kcal(who.max_stored_kcal() / 2);
    who.stomach.empty();
    who.set_all_parts_hp_to_max();
    who.inv_clear();
    get_map().ter_set(who.bub_pos(), ter_id("t_floor"));
}

auto eat(const std::string& id) -> void {
    auto& who = get_avatar();
    auto& food = who.i_add(item::spawn(id));
    // A question about wasted food cannot be answered, so leave room for it.
    who.set_thirst(100);
    who.set_stored_kcal(std::min(who.get_stored_kcal(), who.max_stored_kcal() / 2));
    who.stomach.empty();
    who.set_moves(1000);
    who.consume(food);
    std::cout << "MEASURE marloss ate " << id << " moves " << 1000 - who.get_moves() << std::endl;
}

/// The wake-up does not matter for the next dose.
auto wake() -> void {
    auto& who = get_avatar();
    for (auto pass = 0; pass < 2; ++pass) {
        who.remove_effect(efftype_id("sleep"));
        who.remove_effect(efftype_id("lying_down"));
        who.process_effects();
    }
}

/// The three marloss colors in order up to THRESH_MARLOSS and THRESH_MYCUS with a save after
/// each step, then the other paths: a repeated color, rejection, avoidance, datura, honeycomb
/// and harvest of marloss plants. The random effect of an unknown color is repeated from the
/// same body until the wanted one comes.
TEST_CASE_METHOD(native_saves, "rusty_twilight_sm_marloss", "[.][crt_native_sm_marloss]") {
    prepare("CRT Marloss", point(8, 8));
    set_time(calendar::turn_zero + 10_days + 12_hours);
    use_real_mapgen();
    const auto roll = rng_scope{2654435761U};
    auto& who = get_avatar();
    auto& here = get_map();
    const auto at = who.bub_pos();

    // Eat until the color trait or the threshold comes. A failed try is undone.
    const auto until = [&](const std::string& food, const std::string& trait) {
        const auto before = [&] {
            auto had = std::vector<trait_id>{};
            for (const auto& t : who.get_mutations()) { had.push_back(t); }
            return had;
        }();
        const auto habits = who.addictions;
        for (auto tries = 1; tries <= 200; ++tries) {
            eat(food);
            if (who.has_trait(trait_id(trait))) {
                std::cout << "MEASURE marloss " << trait << " after tries " << tries << std::endl;
                return;
            }
            wake();
            who.addictions = habits;
            who.clear_mutations();
            for (const auto& t : before) { who.set_mutation(t); }
            who.set_pain(0);
            who.set_painkiller(0);
            who.set_thirst(0);
            who.set_fatigue(0);
            who.set_healthy_mod(0);
            who.set_stored_kcal(who.max_stored_kcal() / 2);
            who.stomach.empty();
            who.set_all_parts_hp_to_max();
            who.clear_effects();
            who.inv_clear();
        }
        FAIL("trait never came: " << trait);
    };

    plain_body();
    show("start");
    capture("start");
    until("marloss_berry", "MARLOSS");
    show("berry first");
    capture("one_color");
    eat("marloss_berry");
    show("berry again with MARLOSS");
    until("marloss_gel", "MARLOSS_YELLOW");
    show("gel second");
    capture("two_colors");
    until("marloss_gel", "MARLOSS_YELLOW");
    // The seed asks a yes/no question, which a test cannot answer. Its color is BLUE. Start the
    // other order: red and blue (given as a trait), then yellow as the third color.
    who.unset_mutation(trait_id("MARLOSS_YELLOW"));
    who.set_mutation(trait_id("MARLOSS_BLUE"));
    who.rem_addiction(addiction_id_from_legacy(add_type::MARLOSS_B));
    who.stomach.empty();
    who.set_stored_kcal(who.max_stored_kcal() / 2);
    show("red and blue before third");
    auto& seed = who.i_add(item::spawn("marloss_seed"));
    who.set_thirst(100);
    who.consume(seed);
    show("seed offered, question not answered");
    who.inv_clear();
    until("marloss_gel", "THRESH_MARLOSS");
    show("gel third");
    capture("thresh_marloss");
    wake();
    show("thresh awake");
    eat("marloss_berry");
    show("berry with THRESH_MARLOSS");

    // Harvest of a shrub and a tree with each threshold.
    const auto harvest = override_option("AUTO_FEATURES", "true");
    const auto forage = override_option("AUTO_FORAGING", "both");
    const auto bush = at + point_east;
    const auto tree = at + point_west;
    const auto pick = [&](const std::string& stage) {
        here.i_clear(at);
        here.ter_set(bush, ter_id("t_marloss"));
        here.ter_set(tree, ter_id("t_marloss_tree"));
        iexamine::shrub_marloss(who, bush);
        auto text = std::string{};
        for (const auto* it : here.i_at(at)) {
            text += it->typeId().str() + " x" + std::to_string(it->count()) + "; ";
        }
        std::cout << "MEASURE marloss harvest shrub " << stage << " terrain "
                  << here.ter(bush).id().str() << " items " << text << std::endl;
        here.i_clear(at);
        iexamine::tree_marloss(who, tree);
        text.clear();
        for (const auto* it : here.i_at(at)) {
            text += it->typeId().str() + " x" + std::to_string(it->count()) + "; ";
        }
        std::cout << "MEASURE marloss harvest tree " << stage << " terrain "
                  << here.ter(tree).id().str() << " items " << text << std::endl;
        here.i_clear(at);
        here.ter_set(bush, ter_id("t_floor"));
        here.ter_set(tree, ter_id("t_floor"));
    };
    pick("THRESH_MARLOSS");

    who.add_effect(efftype_id("fungus"), 1_hours);
    who.add_effect(efftype_id("spores"), 1_hours);
    who.set_rad(50);
    who.set_part_hp_cur(bodypart_id("torso"), 20);
    who.set_pain(20);
    show("before mycus fruit");
    eat("mycus_fruit");
    show("mycus fruit with THRESH_MARLOSS");
    auto around = std::string{};
    for (auto y = -3; y <= 3; ++y) {
        for (auto x = -3; x <= 3; ++x) { around += here.ter(at + point(x, y)).id().str() + " "; }
        around += "| ";
    }
    std::cout << "MEASURE marloss ground 7x7 after mycus " << around << std::endl;
    capture("thresh_mycus");
    wake();
    eat("marloss_berry");
    show("berry with THRESH_MYCUS");
    eat("marloss_gel");
    show("gel with THRESH_MYCUS");
    pick("THRESH_MYCUS");
    for (auto n = 1; n <= 6; ++n) {
        who.clear_morale();
        who.set_pain(0);
        who.stomach.empty();
        eat("mycus_fruit");
        show("mycus fruit again " + std::to_string(n));
    }

    plain_body();
    pick("no threshold");
    who.set_mutation(trait_id("M_DEPENDENT"));
    who.set_mutation(trait_id("THRESH_MYCUS"));
    pick("THRESH_MYCUS M_DEPENDENT");

    plain_body();
    eat("mycus_fruit");
    show("mycus fruit unadapted");

    plain_body();
    who.set_mutation(trait_id("THRESH_BIRD"));
    until("marloss_berry", "MARLOSS_AVOID");
    show("rejection by THRESH_BIRD");
    wake();
    eat("marloss_berry");
    show("berry with MARLOSS_AVOID");

    plain_body();
    eat("datura_seed");
    show("datura");
    plain_body();
    who.set_mutation(trait_id("SPIRITUAL"));
    eat("datura_seed");
    show("datura spiritual");
    std::cout << "MEASURE marloss datura spiritual morale_food_good "
              << who.get_morale(MORALE_FOOD_GOOD) << std::endl;
    capture("datura");

    plain_body();
    here.i_clear(at);
    eat("honeycomb");
    auto text = std::string{};
    for (const auto* it : here.i_at(at)) {
        text += it->typeId().str() + " count " + std::to_string(it->count()) + "; ";
    }
    show("honeycomb");
    std::cout << "MEASURE marloss honeycomb ground " << text << std::endl;
}

} // namespace
#endif
