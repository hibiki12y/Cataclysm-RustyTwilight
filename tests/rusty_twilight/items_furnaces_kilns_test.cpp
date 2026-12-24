#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "game.h"
#    include "iexamine.h"
#    include "item.h"
#    include "item/material.h"
#    include "itype.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "native_saves.h"
#    include "type_id.h"

#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

auto show_tile(const std::string& when, const tripoint_bub_ms& p) -> void {
    auto& here = get_map();
    auto text = std::string{};
    for (const auto* it : here.i_at(p)) {
        text +=
            it->typeId().str() + " count " + std::to_string(it->count()) + " volume_ml "
            + std::to_string(to_milliliter(it->volume())) + " weight_g "
            + std::to_string(to_gram(it->weight())) + " age_s "
            + std::to_string(to_seconds<int>(it->age())) + "; ";
    }
    WARN(when << " " << here.furn(p).id().str() << " holds " << text);
}

/// Kiln and arc furnace yields, from the formula of the source with BN item volumes.
auto yields() -> void {
    struct kind {
        std::string fuel;
        std::string unfinished;
        std::string product;
    };
    for (const auto& k :
         {kind{"log", "unfinished_charcoal", "charcoal"},
          kind{"cac2powder", "unfinished_cac2", "chem_carbide"}}) {
        for (const auto* id : {k.unfinished.c_str(), k.product.c_str()}) {
            const auto one = item::spawn(id, calendar::turn);
            WARN(id << " charges per liter " << itype_id(id)->charges_per_volume(1_liter)
                    << " stack_size " << one->type->stack_size << " volume_ml "
                    << to_milliliter(one->type->volume));
        }
        for (const auto input : {250_ml, 500_ml, 1_liter, 5_liter, 20_liter, 100_liter}) {
            auto text = std::string{};
            for (const auto skill : {0, 3, 10}) {
                const auto output = (100 - (60 - 2 * skill)) * input / 100;
                const auto lit = itype_id(k.unfinished)->charges_per_volume(output);
                auto held = item::spawn(k.unfinished, calendar::turn);
                held->charges = lit;
                const auto done =
                    lit < 1 ? 0 : itype_id(k.product)->charges_per_volume(held->volume());
                text += "fabrication " + std::to_string(skill) + " unfinished "
                      + std::to_string(lit) + " finished " + std::to_string(done) + "; ";
            }
            WARN(k.product << " input_ml " << to_milliliter(input) << " " << text);
        }
    }
}

/// Each compactable metal with what it accepts and the weight of each output.
auto metals() -> void {
    for (const auto& m : materials::get_compactable()) {
        auto text = std::string{};
        for (const auto& a : m.compact_accepts()) { text += a.str() + " "; }
        text += "-> ";
        for (const auto& out : m.compacts_into()) {
            const auto one =
                item::spawn_temporary(out, calendar::start_of_cataclysm, item::solitary_tag{});
            text += out.str() + " " + std::to_string(to_gram(one->weight())) + " g; ";
        }
        WARN("compact " << m.ident().str() << " accepts " << text);
    }
}

/// Save kilns, a metal kiln and an arc furnace, first loaded and then burning, and a compactor
/// with metal in it. Call the real BN examine functions for the empty furnaces (they cannot ask
/// their yes/no question in a test, so they must leave the load alone) and for the burning ones
/// one turn before and at the end of their time, also far away in time.
TEST_CASE_METHOD(
    native_saves, "rusty_twilight_items_furnaces_kilns", "[.][crt_native_items_furnaces_kilns]") {
    prepare("CRT Collier");
    set_time(calendar::turn_zero + 100_days + 12_hours);
    use_real_mapgen();
    const auto roll = rng_scope{2654435761U};
    auto& who = get_avatar();
    auto& here = get_map();
    who.unset_mutation(trait_id("DEBUG_STORAGE"));
    yields();
    metals();

    const auto kiln = who.bub_pos() + point(-2, -2);
    const auto metal = who.bub_pos() + point(0, -2);
    const auto arc = who.bub_pos() + point(2, -2);
    const auto small = who.bub_pos() + point(-2, 2);
    const auto compactor = who.bub_pos() + point(2, 2);
    here.furn_set(kiln, furn_id("f_kiln_empty"));
    here.furn_set(metal, furn_id("f_kiln_metal_empty"));
    here.furn_set(arc, furn_id("f_arcfurnace_empty"));
    here.furn_set(small, furn_id("f_kiln_empty"));
    here.furn_set(compactor, furn_id("f_recycler"));
    const auto put = [&](const tripoint_bub_ms& p, const std::string& id, const int count) {
        for (auto i = 0; i < count; ++i) { here.add_item(p, item::spawn(id, calendar::turn)); }
    };
    put(kiln, "log", 2);
    put(kiln, "bone", 3);
    put(metal, "2x4", 4);
    auto coke = item::spawn("cac2powder", calendar::turn);
    WARN("cac2powder default charges "
         << coke->charges << " volume_ml " << to_milliliter(coke->volume()));
    here.add_item(arc, std::move(coke));
    put(small, "splinter", 1);
    put(compactor, "steel_chunk", 5);
    put(compactor, "scrap", 7);

    const auto before = std::vector<tripoint_bub_ms>{kiln, metal, arc, small};
    for (const auto& p : before) { show_tile("loaded", p); }
    show_tile("loaded", compactor);
    capture("loaded");
    // No fire source and no power: the examine functions only write messages.
    iexamine::kiln_empty(who, kiln);
    iexamine::arcfurnace_empty(who, arc);
    who.i_add(item::spawn("lighter", calendar::turn), false);
    iexamine::kiln_empty(who, kiln);
    CHECK(here.furn(kiln) == furn_id("f_kiln_empty"));
    CHECK(here.furn(arc) == furn_id("f_arcfurnace_empty"));

    // The state of a lit furnace, as the source makes it for fabrication 0.
    const auto light =
        [&](const tripoint_bub_ms& p, const std::string& furn, const std::string& id) {
            auto input = 0_ml;
            for (const auto* it : here.i_at(p)) { input += it->volume(); }
            const auto charges = itype_id(id)->charges_per_volume((100 - 60) * input / 100);
            here.i_clear(p);
            here.furn_set(p, furn_id(furn));
            auto product = item::spawn(id, calendar::turn);
            product->charges = charges;
            WARN(furn << " input_ml " << to_milliliter(input) << " gives " << charges << " " << id);
            here.add_item(p, std::move(product));
        };
    light(kiln, "f_kiln_full", "unfinished_charcoal");
    light(metal, "f_kiln_metal_full", "unfinished_charcoal");
    light(arc, "f_arcfurnace_full", "unfinished_cac2");
    for (const auto& p : {kiln, metal, arc}) { show_tile("lit", p); }
    capture("lit");

    const auto start = calendar::turn;
    calendar::turn = start + 1_hours;
    iexamine::kiln_full(who, kiln);
    iexamine::arcfurnace_full(who, arc);
    capture("one_hour");
    calendar::turn = start + 30_days;
    iexamine::kiln_full(who, kiln);
    iexamine::kiln_full(who, metal);
    iexamine::arcfurnace_full(who, arc);
    CHECK(here.furn(kiln) == furn_id("f_kiln_empty"));
    CHECK(here.furn(metal) == furn_id("f_kiln_metal_empty"));
    CHECK(here.furn(arc) == furn_id("f_arcfurnace_empty"));
    for (const auto& p : {kiln, metal, arc}) { show_tile("finished after 30 days", p); }
    capture("finished");

    // A burning furnace that someone emptied goes back to empty.
    here.furn_set(small, furn_id("f_kiln_full"));
    here.i_clear(small);
    iexamine::kiln_full(who, small);
    CHECK(here.furn(small) == furn_id("f_kiln_empty"));
}

} // namespace
#endif
