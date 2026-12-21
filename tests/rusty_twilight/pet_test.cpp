#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "activity_handlers.h"
#    include "avatar.h"
#    include "avatar_action.h"
#    include "ballistics.h"
#    include "cached_options.h"
#    include "cursesdef.h"
#    include "dispersion.h"
#    include "effect.h"
#    include "explosion.h"
#    include "flag.h"
#    include "game.h"
#    include "game/damage.h"
#    include "game_ui.h"
#    include "input.h"
#    include "item.h"
#    include "iuse.h"
#    include "map/field_type.h"
#    include "map/map.h"
#    include "map/mapbuffer.h"
#    include "math/rng_scope.h"
#    include "monexamine.h"
#    include "monster.h"
#    include "morale_types.h"
#    include "mtype.h"
#    include "native_saves.h"
#    include "options.h"
#    include "output.h"
#    include "player_activity.h"
#    include "projectile.h"
#    include "ranged.h"
#    include "relic.h"
#    include "type_id.h"
#    include "units_energy.h"

#    include <SDL3/SDL_events.h>
#    include <algorithm>
#    include <initializer_list>
#    include <string>

namespace {

using crt_test::native_saves;

/// The native pet and friendly-creature menus need an initialized display,
/// even when the test is running with SDL's offscreen video driver.
struct pet_menu_window {
    restore_on_out_of_scope<int> width{TERMX};
    restore_on_out_of_scope<int> height{TERMY};

    restore_on_out_of_scope<int> popup_width{FULL_SCREEN_WIDTH};
    restore_on_out_of_scope<int> popup_height{FULL_SCREEN_HEIGHT};

    pet_menu_window() {
        // SDL startup reloads the base options. Retain the world's mod options.
        const auto options = restore_on_out_of_scope<options_manager>(get_options());
        const auto restore = restore_on_out_of_scope<bool>(test_mode);
        test_mode = false;
        // These defaults come from main() before the display is created.
        FULL_SCREEN_WIDTH = 80;
        FULL_SCREEN_HEIGHT = 24;
        catacurses::init_interface();
        game_ui::init_ui();
    }

    ~pet_menu_window() { catacurses::endwin(); }
};

/// Send one event per response so that nested menus read their own keys.
auto queue_responses(std::initializer_list<const char*> keys) -> void {
    for (const auto* key : keys) {
        auto event = SDL_Event{};
        event.type = SDL_EVENT_TEXT_INPUT;
        event.text.text = key;
        REQUIRE(SDL_PushEvent(&event));
    }
}

/// Drive the production interaction menu and check the cost of its last action.
auto pet_choice(monster& target, std::initializer_list<const char*> keys, int cost = 0) -> void {
    const auto start = get_avatar().get_moves();
    const auto restore = restore_on_out_of_scope<bool>(test_mode);
    test_mode = false;
    queue_responses(keys);
    if (target.is_pet()) {
        // Placing items starts a stash activity and returns false so
        // the caller can continue processing the selected items.
        REQUIRE(monexamine::pet_menu(target) == (**keys.begin() != 'g'));
    } else {
        REQUIRE(target.attitude_to(get_avatar()) == Attitude::A_FRIENDLY);
        REQUIRE(monexamine::mfriend_menu(target));
    }
    REQUIRE(inp_mngr.get_previously_pressed_key() == **(keys.end() - 1));
    REQUIRE(get_avatar().get_moves() == start - cost);
}


/// Verify that the rope selected in the pet menu survives tying, leading,
/// removal and death. The long rope must never be a valid leash here.
TEST_CASE_METHOD(native_saves, "rusty_twilight_dog_leash", "[.][crt_native_dog_leash]") {
    prepare("CRT Leash", point(6, 6));
    auto& who = get_avatar();
    const auto at = who.bub_pos() + point_east;
    auto* const dog = g->place_critter_at(mtype_id("mon_dog"), at);
    REQUIRE(dog != nullptr);
    dog->make_pet();
    dog->unique_name = "Cedar";
    REQUIRE_FALSE(who.wear_item(item::spawn("backpack"), false));
    auto& hemp = who.i_add(item::spawn("rope_6"));
    auto& nylon = who.i_add(item::spawn("rope_6_plastic"));
    auto& long_rope = who.i_add(item::spawn("rope_30"));
    REQUIRE(hemp.has_flag(flag_TIE_UP));
    REQUIRE(nylon.has_flag(flag_TIE_UP));
    REQUIRE_FALSE(long_rope.has_flag(flag_TIE_UP));
    who.set_moves(100);
    disable_mapgen = false;

    const auto window = pet_menu_window{};
    const auto tied = efftype_id("tied");
    const auto led = efftype_id("led_by_leash");
    const auto leashed = efftype_id("leashed");
    const auto save = [&](const std::string& stage, const item* rope) {
        REQUIRE(dog->is_pet());
        REQUIRE(dog->bub_pos() == at);
        REQUIRE(dog->get_tied_item() == rope);
        REQUIRE(dog->has_effect(leashed) == (rope != nullptr));
        REQUIRE(who.amount_of(hemp.typeId()) == (rope == &hemp ? 0 : 1));
        REQUIRE(who.amount_of(nylon.typeId()) == (rope == &nylon ? 0 : 1));
        REQUIRE(who.amount_of(long_rope.typeId()) == 1);
        capture(stage);
    };
    // The first row cancels. The second and third rows are real ropes.
    pet_choice(*dog, {"l", "1"});
    save("before", nullptr);
    pet_choice(*dog, {"l", "3"});
    save("leashed", &nylon);
    pet_choice(*dog, {"t"});
    REQUIRE(dog->has_effect(tied));
    save("tied", &nylon);
    pet_choice(*dog, {"u"});
    REQUIRE_FALSE(dog->has_effect(tied));
    save("untied", &nylon);
    pet_choice(*dog, {"t"});
    pet_choice(*dog, {"P"});
    REQUIRE_FALSE(dog->has_effect(tied));
    REQUIRE(dog->has_effect(led));
    save("leading", &nylon);
    pet_choice(*dog, {"t"});
    REQUIRE(dog->has_effect(tied));
    REQUIRE(dog->has_effect(led));
    save("held", &nylon);
    pet_choice(*dog, {"u"});
    pet_choice(*dog, {"P"});
    REQUIRE_FALSE(dog->has_effect(led));
    save("stopped", &nylon);
    pet_choice(*dog, {"T"});
    save("returned", nullptr);
    const auto owned = who.items_with([&](const auto& it) { return &it == &nylon; });
    REQUIRE(owned.size() == 1);

    // Accept the default choice, then recover that same object from the body.
    pet_choice(*dog, {"l", "\n"});
    save("first", &hemp);
    dog->die(nullptr);
    g->cleanup_dead();
    REQUIRE(std::ranges::count(get_map().i_at(at), &hemp) == 1);
    REQUIRE(who.amount_of(hemp.typeId()) == 0);
    capture("dead");
}

/// Use both native interaction menus to compare a blocked push with an
/// ordinary step. Replace a pit with sparks on open ground to check field
/// avoidance separately. Capture each balance before the next turn awards moves.
TEST_CASE_METHOD(native_saves, "rusty_twilight_pet_push", "[.][crt_native_pet_push]") {
    prepare("CRT Push", point(6, 6));
    const auto window = pet_menu_window{};
    auto& who = get_avatar();
    const auto origin = who.bub_pos();
    const auto add = [&](const auto& delta, const auto& name) -> monster& {
        auto* const animal = g->place_critter_at(mtype_id("mon_dog"), origin + delta);
        REQUIRE(animal != nullptr);
        animal->make_pet();
        animal->unique_name = name;
        animal->set_moves(0);
        return *animal;
    };
    auto& dog = add(point_east, "Cedar");
    auto& wall = add(point_west, "Willow");
    auto& busy = add(point_north, "Oak");
    auto& other = add(point(0, -2), "Birch");
    auto& pit = add(point_south, "Elm");
    REQUIRE(pit.has_flag(MF_AVOID_DANGER_1));
    auto* const drone = g->place_critter_at(mtype_id("mon_manhack"), origin + point(1, 1));
    REQUIRE(drone != nullptr);
    drone->make_pet();
    drone->remove_effect(efftype_id("pet"));
    drone->unique_name = "Scout";
    drone->set_moves(0);
    get_map().ter_set(origin + point(-2, 0), ter_id("t_rock"));
    get_map().ter_set(origin + point(0, 2), ter_id("t_pit"));
    who.set_moves(200);
    disable_mapgen = false;
    capture("before");
    pet_choice(wall, {"p"}, 30);
    pet_choice(busy, {"p"}, 30);
    pet_choice(pit, {"p"}, 30);
    REQUIRE(wall.bub_pos() == origin + point_west);
    REQUIRE(busy.bub_pos() == origin + point_north);
    REQUIRE(other.bub_pos() == origin + point(0, -2));
    REQUIRE(pit.bub_pos() == origin + point_south);
    REQUIRE(wall.get_moves() == 0);
    REQUIRE(busy.get_moves() == 0);
    REQUIRE(other.get_moves() == 0);
    REQUIRE(pit.get_moves() == 0);
    capture("blocked");
    pet_choice(dog, {"p"}, 30);
    REQUIRE(dog.bub_pos() == origin + point(2, 0));
    REQUIRE(dog.get_moves() == -100);
    capture("moved");
    pet_choice(*drone, {"p"}, 30);
    REQUIRE(drone->bub_pos() == origin + point(2, 2));
    REQUIRE(drone->get_moves() == -100);
    REQUIRE(who.get_moves() == 50);
    REQUIRE(who.bub_pos() == origin);
    capture("diagonal");

    const auto destination = origin + point(0, 2);
    get_map().ter_set(destination, ter_id("t_floor"));
    REQUIRE(get_map().add_field(destination, fd_electricity, 1, 0_turns, false));
    capture("sparks");
    pet_choice(pit, {"p"}, 30);
    REQUIRE(pit.bub_pos() == origin + point_south);
    REQUIRE(pit.get_moves() == 0);
    REQUIRE(who.get_moves() == 20);
}

/// Compare the pet and non-pet rename dialogs, including the 20-cell
/// limit. Only the ordered drone should ignore enemies, even a turn later.
TEST_CASE_METHOD(native_saves, "rusty_twilight_pet_orders", "[.][crt_native_pet_orders]") {
    prepare("CRT Orders", point(6, 6));
    auto& who = get_avatar();
    const auto window = pet_menu_window{};
    const auto add = [&](const mtype_id& kind, const point& dir, bool pet) -> monster& {
        auto* const actor = g->place_critter_at(kind, who.bub_pos() + dir);
        REQUIRE(actor != nullptr);
        actor->make_pet();
        if (!pet) { actor->remove_effect(efftype_id("pet")); }
        REQUIRE(actor->is_pet() == pet);
        return *actor;
    };
    auto& dog = add(mtype_id("mon_dog"), point_east, true);
    auto& friend_dog = add(mtype_id("mon_dog"), point_north, false);
    auto& drone = add(mtype_id("mon_manhack"), point_west, false);
    auto& other = add(mtype_id("mon_manhack"), point_south, true);
    dog.unique_name = "Cedar";
    drone.unique_name = "Scout";
    other.unique_name = "Echo";
    REQUIRE_FALSE(dog.has_flag(MF_CAN_BE_ORDERED));
    REQUIRE_FALSE(friend_dog.has_flag(MF_CAN_BE_ORDERED));
    REQUIRE(drone.has_flag(MF_CAN_BE_ORDERED));
    REQUIRE(other.has_flag(MF_CAN_BE_ORDERED));
    const auto docile = efftype_id("docile");
    const auto save = [&](const std::string& stage, bool quiet) {
        REQUIRE_FALSE(dog.has_effect(docile));
        REQUIRE_FALSE(friend_dog.has_effect(docile));
        REQUIRE_FALSE(other.has_effect(docile));
        REQUIRE(drone.has_effect(docile) == quiet);
        REQUIRE(who.get_moves() == 100);
        capture(stage);
    };
    who.set_moves(100);
    disable_mapgen = false;
    save("before", false);
    pet_choice(dog, {"e", "\n"});
    REQUIRE(dog.unique_name == "Cedar");
    pet_choice(dog, {"e", "Discard", "\x1b"});
    REQUIRE(dog.unique_name == "Cedar");
    pet_choice(dog, {"e", "달빛", "\n"});
    REQUIRE(dog.unique_name == "달빛");
    save("named", false);
    pet_choice(friend_dog, {"e", "Willow", "\n"});
    REQUIRE(friend_dog.unique_name == "Willow");
    save("friendly", false);
    pet_choice(drone, {"O"});
    REQUIRE(drone.get_effect(docile).is_permanent());
    save("quiet", true);
    calendar::turn += 1_turns;
    drone.process_effects();
    save("later", true);
    pet_choice(drone, {"O"});
    save("alert", false);
    pet_choice(dog, {"e", "가나다라마바사아자차카", "\n"});
    REQUIRE(dog.unique_name == "가나다라마바사아자차");
    save("wide", false);
    pet_choice(dog, {"e", "01234567890123456789X", "\n"});
    REQUIRE(dog.unique_name == "01234567890123456789");
    save("limit", false);
}


/// Keep the animal still and its physical leash separate from the cargo.
auto tied_dog() -> monster* {
    auto* const dog = g->place_critter_at(mtype_id("mon_dog"), get_avatar().bub_pos() + point_east);
    REQUIRE(dog != nullptr);
    dog->make_pet();
    dog->unique_name = "Cedar";
    dog->set_tied_item(item::spawn("rope_6_plastic"));
    dog->add_effect(efftype_id("leashed"), 1_turns);
    dog->get_effect(efftype_id("leashed")).set_permanent();
    monexamine::tie_pet(*dog);
    return dog;
}

/// Select the actual pack in the inventory picker. A full pack drops
/// at the owner's feet when removed, but on the dog's tile when it dies.
TEST_CASE_METHOD(native_saves, "rusty_twilight_pet_bag", "[.][crt_native_pet_bag]") {
    prepare("CRT Bag", point(6, 6));
    const auto window = pet_menu_window{};
    auto& who = get_avatar();
    const auto home = who.bub_pos();
    const auto at = home + point_east;
    auto* const dog = tied_dog();
    auto& bag = who.i_add(item::spawn("fanny"));
    who.inv_reassign_item(bag, 'v');
    REQUIRE(bag.invlet == 'v');
    REQUIRE(bag.get_storage() == 3000_ml);
    REQUIRE(dog->weight_capacity() == 9000_gram);
    const auto save = [&](const std::string& stage, bool fitted) {
        REQUIRE((dog->get_storage_item() == &bag) == fitted);
        REQUIRE(dog->has_effect(efftype_id("has_bag")) == fitted);
        REQUIRE(dog->get_tied_item() != nullptr);
        who.set_moves(100);
        capture(stage);
    };
    disable_mapgen = false;
    save("before", false);
    pet_choice(*dog, {"b", "v"}, 200);
    REQUIRE(dog->get_carried_volume() == 0_ml);
    REQUIRE(dog->get_carried_weight() == bag.weight());
    save("attached", true);
    pet_choice(*dog, {"b"}, 200);
    REQUIRE(std::ranges::count(get_map().i_at(home), &bag) == 1);
    save("removed", false);

    // A native pack separates its wearable container from loose items.
    dog->set_storage_item(bag.detach());
    dog->add_item(item::spawn("rock"));
    dog->add_item(item::spawn("rope_6"));
    REQUIRE(dog->get_items().size() == 2);
    auto* const stone = dog->get_items().front();
    auto* const rope = dog->get_items().back();
    REQUIRE(dog->get_carried_volume() == stone->volume() + rope->volume());
    REQUIRE(dog->get_carried_weight() == bag.weight() + stone->weight() + rope->weight());
    save("loaded", true);
    pet_choice(*dog, {"b"}, 400);
    REQUIRE(dog->get_items().empty());
    for (const auto* it : {&bag, stone, rope}) {
        REQUIRE(std::ranges::count(get_map().i_at(home), it) == 1);
    }
    save("unpacked", false);
    dog->set_storage_item(bag.detach());
    dog->add_item(stone->detach());
    dog->add_item(rope->detach());
    dog->die(nullptr);
    g->cleanup_dead();
    for (const auto* it : {&bag, stone, rope}) {
        REQUIRE(std::ranges::count(get_map().i_at(at), it) == 1);
    }
    REQUIRE(get_map().i_at(home).empty());
    capture("dead");
}


/// Select one physical item at a time with the native multidrop picker,
/// complete its stash activity, then retrieve the second slot or dump both.
TEST_CASE_METHOD(native_saves, "rusty_twilight_pet_stash", "[.][crt_native_pet_stash]") {
    prepare("CRT Stash", point(6, 6));
    const auto window = pet_menu_window{};
    auto& who = get_avatar();
    const auto home = who.bub_pos();
    auto* const dog = tied_dog();
    dog->set_storage_item(item::spawn("fanny"));
    const auto waiting = efftype_id("ai_waiting");
    auto& stone = who.i_add(item::spawn("rock"));
    auto& rope = who.i_add(item::spawn("rope_6"));
    const auto save = [&](const std::string& stage) {
        REQUIRE_FALSE(dog->has_effect(waiting));
        REQUIRE(dog->get_storage_item() != nullptr);
        REQUIRE(dog->get_tied_item() != nullptr);
        REQUIRE(who.activity->is_null());
        capture(stage);
    };
    const auto give = [&](item& object, int cost) {
        who.inv_reassign_item(object, 'v');
        REQUIRE(object.invlet == 'v');
        REQUIRE(object.obtain_cost(who, 1) == cost);
        who.set_moves(100);
        pet_choice(*dog, {"g", "v", "\n"});
        REQUIRE(who.activity->id() == activity_id("ACT_STASH"));
        REQUIRE(dog->has_effect(waiting));
        who.activity->do_turn(who);
        REQUIRE(who.get_moves() == 100 - cost);
        REQUIRE_FALSE(dog->has_effect(waiting));
        REQUIRE(std::ranges::count(dog->get_items(), &object) == 1);
    };
    disable_mapgen = false;
    who.set_moves(100);
    save("before");
    give(stone, 112);
    save("stone");
    give(rope, 118);
    REQUIRE(dog->get_items().size() == 2);
    save("both");
    pet_choice(*dog, {"G", "1"});
    REQUIRE(dog->get_items().size() == 2);
    pet_choice(*dog, {"G", "3"});
    REQUIRE(dog->get_items().size() == 1);
    REQUIRE(dog->get_items().front() == &stone);
    REQUIRE(who.amount_of(rope.typeId()) == 1);
    save("selected");
    give(rope, 118);
    save("restored");
    pet_choice(*dog, {"d"}, 200);
    REQUIRE(dog->get_items().empty());
    REQUIRE(std::ranges::count(get_map().i_at(home), &stone) == 1);
    REQUIRE(std::ranges::count(get_map().i_at(home), &rope) == 1);
    save("empty");
}

/// Select a real suit of barding while the dog carries a loaded pack.
/// Check the extra resistance and the different drop locations of gear.
TEST_CASE_METHOD(native_saves, "rusty_twilight_pet_armor", "[.][crt_native_pet_armor]") {
    prepare("CRT Armor", point(6, 6));
    const auto window = pet_menu_window{};
    auto& who = get_avatar();
    const auto home = who.bub_pos();
    const auto at = home + point_east;
    auto* const dog = tied_dog();
    auto& armor = who.i_add(item::spawn("leather_armor_small_quadruped"));
    who.inv_reassign_item(armor, 'v');
    REQUIRE(armor.invlet == 'v');
    REQUIRE(armor.weight() == 3000_gram);
    REQUIRE(dog->weight_capacity() == 9000_gram);
    REQUIRE(dog->type->bodytype == armor.get_pet_armor_bodytype());
    REQUIRE(dog->get_volume() >= armor.get_pet_armor_min_vol());
    REQUIRE(dog->get_volume() < armor.get_pet_armor_max_vol());
    // BN rejects a suit equal to the remaining carrying allowance.
    for (auto i = 0; i < 12; ++i) { dog->add_item(item::spawn("rock")); }
    REQUIRE(dog->get_carried_weight() + armor.weight() == dog->weight_capacity());
    who.set_moves(100);
    pet_choice(*dog, {"a", "v"});
    REQUIRE(dog->get_armor_item() == nullptr);
    REQUIRE(who.amount_of(armor.typeId()) == 1);
    while (dog->get_items().size() > 1) { dog->remove_item(dog->get_items().back()); }
    dog->set_storage_item(item::spawn("fanny"));
    auto* const bag = dog->get_storage_item();
    auto* const rope = dog->get_tied_item();
    auto* const rock = dog->get_items().front();
    const auto save = [&](const std::string& stage, bool equipped) {
        REQUIRE((dog->get_armor_item() == &armor) == equipped);
        REQUIRE(dog->has_effect(efftype_id("monster_armor")) == equipped);
        REQUIRE(armor.has_var("pet_armor") == equipped);
        REQUIRE(dog->get_storage_item() == bag);
        REQUIRE(dog->get_tied_item() == rope);
        REQUIRE(dog->get_carried_weight() == (equipped ? 3772_gram : 772_gram));
        REQUIRE(dog->get_carried_volume() == 250_ml);
        for (const auto dt : {DT_BASH, DT_CUT, DT_BULLET}) {
            REQUIRE(dog->get_worn_armor_val(dt) == (equipped ? 8 : 0));
        }
        REQUIRE(dog->get_worn_armor_val(DT_STAB) == (equipped ? 6 : 0));
        REQUIRE(dog->get_worn_armor_val(DT_ACID) == 0);
        REQUIRE(dog->get_worn_armor_val(DT_HEAT) == 0);
        who.set_moves(100);
        capture(stage);
    };
    disable_mapgen = false;
    // The jacket alone is too small for the 4.5 L suit in CRT.
    save("crowded", false);
    REQUIRE_FALSE(who.wear_item(item::spawn("backpack"), false));
    REQUIRE(who.volume_capacity() >= who.volume_carried());
    save("before", false);
    pet_choice(*dog, {"a", "v"}, 200);
    save("equipped", true);
    pet_choice(*dog, {"a"}, 200);
    REQUIRE(std::ranges::count(get_map().i_at(at), &armor) == 1);
    REQUIRE(get_map().i_at(home).empty());
    save("removed", false);
    // Compare a second material mix with nonzero environmental protection.
    auto& acid = who.i_add(item::spawn("acidchitin_armor_small_quadruped"));
    who.inv_reassign_item(acid, 'w');
    REQUIRE(acid.invlet == 'w');
    pet_choice(*dog, {"a", "w"}, 200);
    REQUIRE(dog->get_armor_item() == &acid);
    REQUIRE(dog->get_carried_weight() == 6134_gram);
    for (const auto dt : {DT_BASH, DT_CUT, DT_BULLET}) {
        REQUIRE(dog->get_worn_armor_val(dt) == 15);
    }
    REQUIRE(dog->get_worn_armor_val(DT_STAB) == 12);
    REQUIRE(dog->get_worn_armor_val(DT_ACID) == 7);
    REQUIRE(dog->get_worn_armor_val(DT_HEAT) == 2);
    capture("resistant");
    pet_choice(*dog, {"a"}, 200);
    who.i_add(acid.detach());
    who.i_add(armor.detach());
    who.inv_reassign_item(armor, 'v');
    pet_choice(*dog, {"a", "v"}, 200);
    dog->die(nullptr);
    g->cleanup_dead();
    for (const auto* it : {&armor, bag, rope, rock}) {
        REQUIRE(std::ranges::count(get_map().i_at(at), it) == 1);
    }
    REQUIRE_FALSE(armor.has_var("pet_armor"));
    capture("dead");
}

/// Offer both foods through BN's direction picker. A declined second
/// helping spends a turn without consuming any of the dog's rations.
TEST_CASE_METHOD(native_saves, "rusty_twilight_pet_food", "[.][crt_native_pet_food]") {
    prepare("CRT Food", point(6, 6));
    const auto window = pet_menu_window{};
    auto& who = get_avatar();
    REQUIRE_FALSE(who.wear_item(item::spawn("backpack"), false));
    auto* const dog = g->place_critter_at(mtype_id("mon_dog"), who.bub_pos() + point_east);
    REQUIRE(dog != nullptr);
    dog->unique_name = "Cedar";
    REQUIRE_FALSE(dog->is_pet());
    auto& wrong = who.i_add(item::spawn("catfood"));
    auto& meal = who.i_add(item::spawn("dogfood", calendar::turn, 4));
    REQUIRE(meal.charges == 4);
    const auto fed = efftype_id("well_fed");
    const auto bonding = efftype_id("pet_bonding");
    const auto feed = [&](item& food, const char* key, const char* answer = nullptr) {
        who.set_moves(100);
        const auto restore = restore_on_out_of_scope<bool>(test_mode);
        test_mode = false;
        auto direction = SDL_Event{};
        direction.type = SDL_EVENT_TEXT_INPUT;
        direction.text.text = key;
        REQUIRE(SDL_PushEvent(&direction));
        if (answer != nullptr) {
            auto confirmation = SDL_Event{};
            confirmation.type = SDL_EVENT_TEXT_INPUT;
            confirmation.text.text = answer;
            REQUIRE(SDL_PushEvent(&confirmation));
        }
        const auto roll = rng_scope{42};
        REQUIRE(iuse::petfood(&who, &food, false, who.bub_pos()) == 0);
        REQUIRE(who.get_moves() == (*key == '\x1b' ? 100 : 0));
        if (*key != '\x1b') {
            calendar::turn += 1_turns;
            dog->process_effects();
        }
    };
    disable_mapgen = false;
    who.set_moves(100);
    capture("before");
    feed(meal, "\x1b");
    REQUIRE(meal.charges == 4);
    REQUIRE_FALSE(dog->is_pet());
    feed(wrong, "6");
    REQUIRE(wrong.charges == 1);
    REQUIRE_FALSE(dog->is_pet());
    REQUIRE(dog->pet_bond_level == 0);
    capture("refused");
    feed(meal, "6");
    REQUIRE(meal.charges == 3);
    REQUIRE(dog->is_pet());
    REQUIRE(dog->pet_bond_level == 1);
    REQUIRE(dog->get_effect_dur(fed) == 24_hours - 1_turns);
    REQUIRE(dog->get_effect_dur(bonding) == 8_hours - 1_turns);
    capture("tamed");
    feed(meal, "6", "N");
    REQUIRE(meal.charges == 3);
    REQUIRE(dog->pet_bond_level == 1);
    REQUIRE(dog->get_effect_dur(fed) == 24_hours - 2_turns);
    REQUIRE(dog->get_effect_dur(bonding) == 8_hours - 2_turns);
    capture("declined");
    feed(meal, "6", "Y");
    REQUIRE(meal.charges == 2);
    REQUIRE(dog->get_effect_dur(fed) == 24_hours - 1_turns);
    REQUIRE(dog->pet_bond_level >= 1);
    REQUIRE(dog->pet_bond_level <= 2);
    REQUIRE(dog->get_effect_dur(bonding) == 8_hours * dog->pet_bond_level - 3_turns);
    capture("refreshed");

    // Start one point below the cap with both timers expired.
    dog->remove_effect(fed);
    dog->remove_effect(bonding);
    dog->pet_bond_level = monster::pet_bond_max_level - 1;
    capture("trusted");
    feed(meal, "6");
    REQUIRE(meal.charges == 1);
    REQUIRE(dog->pet_bond_level == monster::pet_bond_max_level);
    REQUIRE(dog->bonded_character_id == who.getID());
    capture("bonded");
    feed(meal, "6", "Y");
    REQUIRE(who.charges_of(itype_id("dogfood")) == 0);
    REQUIRE(dog->pet_bond_level == monster::pet_bond_max_level);
    REQUIRE(dog->bonded_character_id == who.getID());
    REQUIRE(dog->get_effect_dur(bonding) == 8_hours - 2_turns);
    capture("last");
}

/// Choose play in the pet menu, interrupt after ten turns and check
/// when the dog bonds, the waiting effect clears and morale is awarded.
TEST_CASE_METHOD(native_saves, "rusty_twilight_pet_play", "[.][crt_native_pet_play]") {
    prepare("CRT Play", point(6, 6));
    const auto window = pet_menu_window{};
    auto& who = get_avatar();
    auto* const dog = tied_dog();
    REQUIRE(dog->has_flag(MF_CANPLAY));
    const auto waiting = efftype_id("ai_waiting");
    const auto bonding = efftype_id("pet_bonding");
    const auto activity = activity_id("ACT_PLAY_WITH_PET");
    disable_mapgen = false;
    who.set_moves(100);
    capture("before");
    pet_choice(*dog, {"y", "N"});
    REQUIRE(who.activity->is_null());
    REQUIRE_FALSE(dog->has_effect(waiting));
    REQUIRE(dog->pet_bond_level == 0);
    const auto roll = rng_scope{42};
    pet_choice(*dog, {"y", "Y"});
    REQUIRE(who.activity->id() == activity);
    REQUIRE(who.activity->moves_total >= 5000);
    REQUIRE(who.activity->moves_total <= 12500);
    REQUIRE(dog->pet_bond_level == 1);
    REQUIRE(dog->get_effect_dur(bonding) == 8_hours);
    REQUIRE(dog->has_effect(waiting));
    REQUIRE_FALSE(who.has_morale(MORALE_PLAY_WITH_PET));
    capture("playing");
    const auto step = [&] {
        who.set_moves(who.get_speed());
        who.activity->do_turn(who);
        calendar::turn += 1_turns;
        dog->process_effects();
    };
    for (auto n = 0; n < 10; ++n) { step(); }
    capture("later");
    who.cancel_activity();
    capture("paused");
    who.set_moves(100);
    pet_choice(*dog, {"y", "Y"});
    REQUIRE(who.activity->id() == activity);
    capture("resumed");
    for (auto n = 0; n < 255 && !who.activity->is_null(); ++n) { step(); }
    REQUIRE(who.activity->is_null());
    REQUIRE_FALSE(dog->has_effect(waiting));
    REQUIRE(who.get_morale(MORALE_PLAY_WITH_PET) >= 3);
    REQUIRE(who.get_morale(MORALE_PLAY_WITH_PET) <= 10);
    capture("done");
}

/// Train a tied dog through the pet menu. Interrupt and resume the first lesson,
/// then compare a failed lesson with guaranteed success for a bonded handler.
TEST_CASE_METHOD(native_saves, "rusty_twilight_pet_training", "[.][crt_native_pet_training]") {
    prepare("CRT Training", point(6, 6));
    const auto window = pet_menu_window{};
    auto& who = get_avatar();
    auto* const dog = tied_dog();
    const auto fed = efftype_id("well_fed");
    const auto waiting = efftype_id("ai_waiting");
    const auto bonding = efftype_id("pet_bonding");
    const auto skill = skill_id("survival");
    const auto training = activity_id("ACT_TRAIN_PET");
    REQUIRE(dog->type->pet_training);
    REQUIRE(dog->type->pet_training->skill == skill);
    REQUIRE(dog->type->pet_training->min_skill == 3);
    REQUIRE(dog->type->pet_training->max_level == 3);
    REQUIRE(dog->get_hp_max() == 30);
    disable_mapgen = false;
    who.set_moves(100);
    who.set_skill_level(skill, 10);
    capture("hungry");
    dog->add_effect(fed, 24_hours);
    who.set_skill_level(skill, 2);
    capture("unskilled");
    who.set_skill_level(skill, 10);
    capture("ready");

    const auto start = [&] {
        who.set_moves(100);
        pet_choice(*dog, {"["});
        REQUIRE(who.activity->id() == training);
        REQUIRE(who.activity->moves_total == 360000);
    };
    const auto advance = [&](int turns) {
        for (auto n = 0; n < turns && !who.activity->is_null(); ++n) {
            who.set_moves(who.get_speed());
            who.activity->do_turn(who);
            calendar::turn += 1_turns;
            dog->process_effects();
        }
    };
    start();
    REQUIRE(dog->get_effect_dur(waiting) == 1_hours);
    REQUIRE(dog->pet_bond_level == 0);
    capture("training");
    advance(10);
    REQUIRE(who.activity->moves_left == 359000);
    REQUIRE(dog->get_effect_dur(waiting) == 1_hours - 10_turns);
    capture("later");
    who.cancel_activity();
    capture("paused");
    start();
    REQUIRE(who.activity->moves_left == 359000);
    REQUIRE(dog->get_effect_dur(waiting) == 2_hours - 10_turns);
    capture("resumed");
    advance(3589);
    REQUIRE(who.activity->moves_left == 100);
    REQUIRE(dog->pet_bond_level == 0);
    capture("last");
    advance(1);
    REQUIRE(who.activity->is_null());
    REQUIRE_FALSE(dog->has_effect(waiting));
    REQUIRE_FALSE(dog->has_effect(fed));
    REQUIRE(dog->training_level == 1);
    REQUIRE(dog->get_hp() == 30);
    REQUIRE(dog->get_hp_max() == 36);
    REQUIRE(dog->get_melee() == Approx(6.9));
    REQUIRE(dog->get_dodge_base() == Approx(3.45));
    REQUIRE(dog->pet_bond_level == 1);
    REQUIRE(dog->get_effect_dur(bonding) == 8_hours - 1_turns);
    capture("done");

    // Repeat at the minimum skill with a fresh bonding window. A failed
    // lesson still spends the meal and gives the dog a chance to bond.
    who.set_skill_level(skill, 3);
    dog->remove_effect(bonding);
    dog->add_effect(fed, 24_hours);
    start();
    advance(3599);
    REQUIRE(who.activity->moves_left == 100);
    {
        const auto miss = rng_scope{100000};
        advance(1);
    }
    REQUIRE(who.activity->is_null());
    REQUIRE_FALSE(dog->has_effect(waiting));
    REQUIRE_FALSE(dog->has_effect(fed));
    REQUIRE(dog->training_level == 1);
    REQUIRE(dog->pet_bond_level == 2);
    capture("failed");

    // The bonded avatar's skill counts twice, so level five guarantees
    // success. Start one level below the dog's limit.
    who.set_skill_level(skill, 5);
    dog->training_level = 2;
    dog->pet_bond_level = monster::pet_bond_max_level;
    dog->bonded_character_id = who.getID();
    dog->remove_effect(bonding);
    dog->add_effect(fed, 24_hours);
    REQUIRE(dog->get_hp_max() == 43);
    capture("bonded");
    start();
    advance(3600);
    REQUIRE(who.activity->is_null());
    REQUIRE(dog->training_level == 3);
    REQUIRE(dog->get_hp_max() == 51);
    REQUIRE(dog->get_hp() == 30);
    REQUIRE_FALSE(dog->has_effect(fed));
    REQUIRE_FALSE(dog->has_effect(bonding));
    capture("maximum");
}

/// Check the flag learned by a horse when it reaches its first training
/// level. The lesson must raise maximum health without healing damage.
TEST_CASE_METHOD(native_saves, "rusty_twilight_pet_horse", "[.][crt_native_pet_horse]") {
    prepare("CRT Horse", point(6, 6));
    const auto window = pet_menu_window{};
    auto& who = get_avatar();
    auto* const horse = g->place_critter_at(mtype_id("mon_horse"), who.bub_pos() + point_east);
    REQUIRE(horse != nullptr);
    horse->make_pet();
    horse->unique_name = "Willow";
    const auto waiting = efftype_id("ai_waiting");
    const auto fed = efftype_id("well_fed");
    horse->add_effect(fed, 24_hours);
    who.set_skill_level(skill_id("survival"), 10);
    who.set_moves(100);
    disable_mapgen = false;
    REQUIRE_FALSE(horse->has_flag(MF_COMBAT_MOUNT));
    REQUIRE(horse->get_hp_max() == 90);
    capture("ready");
    pet_choice(*horse, {"["});
    REQUIRE(who.activity->id() == activity_id("ACT_TRAIN_PET"));
    for (auto n = 0; n < 3600; ++n) {
        who.set_moves(who.get_speed());
        who.activity->do_turn(who);
        calendar::turn += 1_turns;
        horse->process_effects();
    }
    REQUIRE(who.activity->is_null());
    REQUIRE_FALSE(horse->has_effect(waiting));
    REQUIRE_FALSE(horse->has_effect(fed));
    REQUIRE(horse->training_level == 1);
    REQUIRE(horse->get_hp() == 90);
    REQUIRE(horse->get_hp_max() == 108);
    REQUIRE(horse->get_melee() == Approx(6.9));
    REQUIRE(horse->get_dodge_base() == Approx(2.3));
    REQUIRE(horse->has_flag(MF_COMBAT_MOUNT));
    capture("trained");
}

/// Approach a visible zombie at the range boundary, then use a wall and
/// combat training to separate a refused step from a real forced dismount.
TEST_CASE_METHOD(native_saves, "rusty_twilight_mount_fear", "[.][crt_native_mount_fear]") {
    prepare("CRT Mount", point(6, 6));
    auto& who = get_avatar();
    auto& here = get_map();
    set_time(calendar::turn_zero + 12_hours);
    who.set_skill_level(skill_id("survival"), 4);
    const auto start = who.bub_pos() + point_east;
    const auto tile = [&](int dx) { return start + point(dx, 0); };
    for (auto dx = -3; dx <= 18; ++dx) {
        for (auto dy = -2; dy <= 2; ++dy) {
            const auto pos = start + point(dx, dy);
            here.ter_set(pos, ter_id("t_grass"));
            here.furn_set(pos, furn_id("f_null"));
            here.i_clear(pos);
            here.ter_set(pos + tripoint_rel_ms(0, 0, 1), ter_id("t_open_air"));
        }
    }
    auto* const horse = g->place_critter_at(mtype_id("mon_horse"), start);
    REQUIRE(horse != nullptr);
    horse->make_pet();
    horse->unique_name = "Willow";
    REQUIRE(horse->type->has_fear_trigger(mon_trigger::HOSTILE_CLOSE));
    REQUIRE_FALSE(horse->has_flag(MF_COMBAT_MOUNT));
    disable_mapgen = false;
    who.set_moves(100);
    who.mount_creature(*horse);
    REQUIRE(who.is_mounted());
    REQUIRE(who.get_moves() == 0);
    REQUIRE(who.bub_pos() == start);
    who.set_moves(100);
    auto* const foe = g->place_critter_at(mtype_id("mon_zombie"), tile(16));
    REQUIRE(foe != nullptr);
    const auto refresh = [&] {
        g->clear_turn_los_blocker_cache();
        here.build_map_cache(0);
        here.update_visibility_cache(0);
    };
    refresh();
    REQUIRE(foe->attitude_to(who) == Attitude::A_HOSTILE);
    REQUIRE(who.sees(*foe));
    REQUIRE(who.check_mount_will_move(tile(1)));
    capture("far");
    foe->setpos(tile(15));
    refresh();
    REQUIRE(who.sees(*foe));
    REQUIRE_FALSE(who.check_mount_will_move(tile(1)));
    REQUIRE(who.check_mount_will_move(tile(-1)));
    REQUIRE(who.check_mount_will_move(start + point_north));
    capture("limit");
    REQUIRE_FALSE(avatar_action::move(who, here, tripoint_rel_ms::east()));
    REQUIRE(who.bub_pos() == start);
    REQUIRE(who.get_moves() == 80);
    capture("refused");
    who.set_moves(100);
    foe->setpos(tile(10));
    here.ter_set(tile(4), ter_id("t_wall"));
    refresh();
    REQUIRE_FALSE(who.sees(*foe));
    REQUIRE(who.check_mount_will_move(tile(1)));
    REQUIRE_FALSE(who.check_mount_is_spooked());
    capture("hidden");
    here.ter_set(tile(4), ter_id("t_grass"));
    refresh();
    REQUIRE(who.sees(*foe));
    REQUIRE_FALSE(who.check_mount_will_move(tile(1)));
    REQUIRE_FALSE(who.check_mount_is_spooked());
    capture("visible");
    foe->setpos(tile(2));
    for (const auto& pos : here.points_in_radius(start, 1)) {
        if (pos != start && pos != tile(1)) { here.ter_set(pos, ter_id("t_wall")); }
    }
    refresh();
    REQUIRE(who.sees(*foe));
    REQUIRE_FALSE(who.check_mount_will_move(tile(1)));
    capture("near");
    const auto roll = rng_scope{23};
    REQUIRE(who.check_mount_is_spooked());
    REQUIRE_FALSE(who.is_mounted());
    REQUIRE(who.bub_pos() == tile(1));
    REQUIRE(who.get_moves() == -150);
    REQUIRE(who.get_effect_dur(efftype_id("downed")) == 5_turns);
    REQUIRE(horse->get_effect_dur(efftype_id("ai_waiting")) == 5_turns);
    capture("fallen");

    // A horse trained to level one can approach the same enemy.
    who.remove_effect(efftype_id("downed"));
    horse->training_level = 1;
    horse->monster_flags.insert(MF_COMBAT_MOUNT);
    who.mount_creature(*horse);
    who.set_moves(100);
    refresh();
    REQUIRE(who.is_mounted());
    REQUIRE(who.sees(*foe));
    REQUIRE_FALSE(who.check_mount_is_spooked());
    REQUIRE(who.check_mount_will_move(tile(1)));
    capture("trained");
    REQUIRE(avatar_action::move(who, here, tripoint_rel_ms::east()));
    REQUIRE(who.bub_pos() == tile(1));
    REQUIRE(horse->bub_pos() == tile(1));
    capture("approached");
}

/// Submit split stacks to ACT_STASH without opening the inventory selector.
/// Verify the real transfer order, charges, cost and remaining bag space
/// after every tick, including a final slot for a single bandage.
TEST_CASE_METHOD(native_saves, "rusty_twilight_pet_multi", "[.][crt_native_pet_multi]") {
    prepare("CRT Cargo", point(6, 6));
    auto& who = get_avatar();
    REQUIRE_FALSE(who.wear_item(item::spawn("backpack"), false));
    auto* const dog = tied_dog();
    dog->set_storage_item(item::spawn("fanny"));
    const auto waiting = efftype_id("ai_waiting");
    auto& bandages = who.i_add(item::spawn("bandages"));
    auto& ammo = who.i_add(item::spawn("9mm"));
    auto& food = who.i_add(item::spawn("chocolate"));
    auto& rope = who.i_add(item::spawn("rope_6"));
    auto& rock = who.i_add(item::spawn("rock"));
    const auto stash = [&](const drop_locations& selected) {
        dog->add_effect(waiting, 2_turns);
        who.drop(selected, dog->bub_pos(), true);
    };
    struct transfer {
        const char* stage;
        const char* kind;
        int count;
        int moves;
        int mg;
        int ml;
        int wait = 0;
    };
    const auto tick = [&](const transfer& step) {
        CAPTURE(step.stage);
        REQUIRE(who.activity->id() == activity_id("ACT_STASH"));
        REQUIRE(dog->has_effect(waiting));
        who.set_moves(100);
        const auto size = dog->get_items().size();
        who.activity->do_turn(who);
        REQUIRE(who.get_moves() == 100 - step.moves);
        REQUIRE(who.activity->is_null() == (step.wait == 0));
        REQUIRE(dog->get_effect_dur(waiting) == time_duration::from_turns(step.wait));
        REQUIRE(dog->get_items().size() == size + 1);
        REQUIRE(dog->get_items().back()->typeId() == itype_id(step.kind));
        REQUIRE(dog->get_items().back()->count() == step.count);
        REQUIRE(units::to_milligram(dog->get_carried_weight()) == step.mg);
        REQUIRE(units::to_milliliter(dog->get_carried_volume()) == step.ml);
        capture(step.stage);
    };
    disable_mapgen = false;
    who.set_moves(100);
    REQUIRE(bandages.charges == 3);
    REQUIRE(ammo.charges == 50);
    REQUIRE(food.charges == 3);
    capture("before");
    stash({{bandages, 2}});
    tick(
        {.stage = "bandages", .kind = "bandages", .count = 2, .moves = 102, .mg = 412000, .ml = 56});
    REQUIRE(bandages.charges == 1);
    // Equal 250 ml source stacks retain selection order even though the
    // seven rounds actually transferred take up just 35 ml.
    stash({{rope, 1}, {food, 2}, {rock, 1}, {ammo, 7}});
    tick(
        {.stage = "mixed_1",
         .kind = "chocolate",
         .count = 2,
         .moves = 108,
         .mg = 480000,
         .ml = 223,
         .wait = 4});
    tick(
        {.stage = "mixed_2",
         .kind = "rock",
         .count = 1,
         .moves = 112,
         .mg = 980000,
         .ml = 473,
         .wait = 6});
    tick(
        {.stage = "mixed_3",
         .kind = "9mm",
         .count = 7,
         .moves = 101,
         .mg = 1029000,
         .ml = 508,
         .wait = 8});
    tick(
        {.stage = "mixed_4", .kind = "rope_6", .count = 1, .moves = 118, .mg = 1245000, .ml = 868});
    REQUIRE(ammo.charges == 43);
    REQUIRE(food.charges == 1);
    for (auto i = 0; i < 5; ++i) { dog->add_item(item::spawn("rope_6")); }
    dog->add_item(item::spawn("rock"));
    const auto left = dog->get_storage_item()->get_storage() - dog->get_carried_volume();
    REQUIRE(units::to_milliliter(left) == 82);
    REQUIRE(ammo.volume() > left);
    REQUIRE(food.volume() > left);
    REQUIRE(bandages.volume() <= left);
    capture("crowded");
    stash({{bandages, 1}});
    tick(
        {.stage = "partial_1",
         .kind = "bandages",
         .count = 1,
         .moves = 101,
         .mg = 2895000,
         .ml = 2946});
    REQUIRE(dog->get_items().front()->count() == 2);
}

/// Let the player recover normal move credit between real stash ticks.
/// A costly transfer can leave negative moves. Capacity is checked again
/// after each tick, so a later item can end up on the dog's tile.
TEST_CASE_METHOD(native_saves, "rusty_twilight_pet_activity", "[.][crt_native_pet_activity]") {
    prepare("CRT Timed Cargo", point(6, 6));
    auto& who = get_avatar();
    REQUIRE_FALSE(who.wear_item(item::spawn("backpack"), false));
    auto* const dog = tied_dog();
    dog->set_storage_item(item::spawn("fanny"));
    const auto waiting = efftype_id("ai_waiting");
    auto& bandages = who.i_add(item::spawn("bandages"));
    auto& ammo = who.i_add(item::spawn("9mm"));
    auto& food = who.i_add(item::spawn("chocolate"));
    auto& rope = who.i_add(item::spawn("rope_6"));
    auto& rock = who.i_add(item::spawn("rock"));
    const auto tick = [&](int cost, int wait) {
        REQUIRE(who.activity->id() == activity_id("ACT_STASH"));
        const auto credit = who.get_moves();
        REQUIRE(credit > 0);
        who.activity->do_turn(who);
        REQUIRE(who.get_moves() == credit - cost);
        REQUIRE(who.activity->is_null() == (wait == 0));
        REQUIRE(dog->get_effect_dur(waiting) == time_duration::from_turns(wait));
    };
    const auto advance = [&] {
        const auto credit = who.get_moves();
        calendar::turn += 1_turns;
        dog->process_turn();
        who.process_turn();
        REQUIRE(who.get_moves() == credit + 100);
    };
    const auto start = [&] {
        dog->add_effect(waiting, 2_turns);
        who.drop({{rope, 1}, {food, 2}, {rock, 1}, {ammo, 7}, {bandages, 2}}, dog->bub_pos(), true);
        tick(102, 4);
        REQUIRE(who.get_moves() == -2);
        REQUIRE(bandages.charges == 1);
        REQUIRE(dog->get_items().size() == 1);
    };
    disable_mapgen = false;
    who.set_moves(100);
    SECTION("carry credit and split stacks") {
        start();
        capture("first");
        advance();
        REQUIRE(who.get_moves() == 98);
        capture("ready");
        tick(108, 5);
        REQUIRE(food.charges == 1);
        capture("second");
        advance();
        tick(112, 6);
        capture("third");
        advance();
        tick(101, 7);
        REQUIRE(ammo.charges == 43);
        capture("fourth");
        advance();
        tick(118, 0);
        REQUIRE(who.get_moves() == -41);
        REQUIRE(dog->get_items().size() == 5);
        REQUIRE(units::to_milliliter(dog->get_carried_volume()) == 868);
        capture("done");
    }
    SECTION("new cargo displaces queued items") {
        start();
        for (auto i = 0; i < 8; ++i) { dog->add_item(item::spawn("rope_6")); }
        REQUIRE(units::to_milliliter(dog->get_carried_volume()) == 2936);
        capture("filled");
        advance();
        tick(108, 5);
        REQUIRE(food.charges == 1);
        REQUIRE(dog->get_items().size() == 9);
        REQUIRE(get_map().i_at(dog->bub_pos()).size() == 1);
        capture("spilled");
        advance();
        tick(112, 6);
        advance();
        tick(101, 7);
        REQUIRE(ammo.charges == 43);
        REQUIRE(dog->get_items().back()->typeId() == itype_id("9mm"));
        advance();
        tick(118, 0);
        REQUIRE(dog->get_items().size() == 10);
        REQUIRE(units::to_milliliter(dog->get_carried_volume()) == 2971);
        REQUIRE(get_map().i_at(dog->bub_pos()).size() == 3);
        capture("overflow");
    }
}

/// Taking off a worn bag also moves selected contents at zero cost.
/// The free suffix must transfer even after the paid item uses the turn.
TEST_CASE_METHOD(native_saves, "rusty_twilight_pet_tail", "[.][crt_native_pet_tail]") {
    prepare("CRT Free Cargo", point(6, 6));
    auto& who = get_avatar();
    REQUIRE_FALSE(who.wear_item(item::spawn("backpack"), false));
    auto* const dog = tied_dog();
    dog->set_storage_item(item::spawn("fanny"));
    const auto waiting = efftype_id("ai_waiting");
    auto& bandages = who.i_add(item::spawn("bandages"));
    auto& ammo = who.i_add(item::spawn("9mm"));
    auto& bag = who.i_add(item::spawn("fanny"));
    REQUIRE_FALSE(who.wear_item(bag.detach(), false));
    REQUIRE(who.is_worn(bag));
    disable_mapgen = false;
    who.set_moves(100);
    dog->add_effect(waiting, 2_turns);
    who.drop({{bag, 1}, {bandages, 2}, {ammo, 7}}, dog->bub_pos(), true);
    REQUIRE(who.activity->id() == activity_id("ACT_STASH"));
    capture("tail");
    who.activity->do_turn(who);
    capture("finished");
    REQUIRE(who.get_moves() == -150);
    REQUIRE(who.activity->is_null());
    REQUIRE_FALSE(dog->has_effect(waiting));
    REQUIRE(dog->get_items().size() == 3);
    REQUIRE(dog->get_items().back()->count() == 7);
    REQUIRE(ammo.charges == 43);
    REQUIRE(bandages.charges == 1);
}

/// A guaranteed one-point hit makes the final projectile recipient
/// independently observable in both the attack result and the save.
auto direct_projectiles(monster& mount, monster& attacker) -> void {
    auto& rider = get_avatar();
    const auto roll = rng_scope{42};
    const auto start = rider.get_hp();
    for (auto i = 0; i < 16; ++i) {
        const auto body = mount.get_hp();
        const auto pilot = rider.get_hp();
        auto attack = dealt_projectile_attack{};
        attack.proj.speed = 1000;
        attack.proj.impact = damage_instance(DT_TRUE, 1);
        attack.proj.add_effect(ammo_effect_str_id("NO_DAMAGE_SCALING"));
        attack.proj.add_effect(ammo_effect_str_id("NO_CRIT"));
        attack.missed_by = 0.3;
        mount.deal_projectile_attack(&attacker, nullptr, attack);
        REQUIRE(attack.dealt_dam.total_damage() == 1);
        REQUIRE(attack.hit_critter
                == (body == mount.get_hp() ? static_cast<Creature*>(&rider) : &mount));
        REQUIRE(body - mount.get_hp() + pilot - rider.get_hp() == 1);
    }
    REQUIRE(rider.is_mounted());
    REQUIRE((start == rider.get_hp()) == mount.has_flag(MF_MECH_DEFENSIVE));
    REQUIRE(start - rider.get_hp() < 16);
}

/// Keep a horse at the rider's side and move the same zombie into reach.
/// Check when each turn refreshes dodge, which creature attacks and how
/// movement, stamina and damage are charged on each side of the saddle.
TEST_CASE_METHOD(native_saves, "rusty_twilight_mount_melee", "[.][crt_native_mount_melee]") {
    prepare("CRT Rider", point(6, 6));
    auto& who = get_avatar();
    auto& here = get_map();
    who.worn.clear();
    who.reset_encumbrance();
    who.set_skill_level(skill_id("survival"), 4);
    who.set_skill_level(skill_id("dodge"), 4);
    who.set_stamina(who.get_stamina_max());
    const auto spot = who.bub_pos() + point_east;
    auto* const horse = g->place_critter_at(mtype_id("mon_horse"), spot);
    REQUIRE(horse != nullptr);
    horse->make_pet();
    horse->unique_name = "Willow";
    REQUIRE(who.can_mount(*horse));
    disable_mapgen = false;
    who.set_moves(100);
    who.process_turn();
    who.set_moves(100);
    REQUIRE(who.get_dex() == 8);
    REQUIRE(who.dodge_roll() == 30);
    auto* const foe = g->place_critter_at(mtype_id("mon_zombie"), who.bub_pos() + point_west);
    REQUIRE(foe != nullptr);
    REQUIRE(foe->attitude_to(who) == Attitude::A_HOSTILE);
    SECTION("on horseback") {
        foe->setpos(spot + point_east);
        who.mount_creature(*horse);
        REQUIRE(who.is_mounted());
        REQUIRE(who.bub_pos() == spot);
        REQUIRE(who.dodge_roll() == 30);
        REQUIRE(who.get_dodge_bonus() == 0);
        const auto refresh = [&]() {
            who.process_turn();
            who.set_moves(100);
            REQUIRE(who.get_speed() == horse->get_speed());
            REQUIRE(who.get_dodge_bonus() == -4);
            REQUIRE(who.dodge_roll() == 10);
        };
        SECTION("rider attack and defense") {
            capture("fresh");
            refresh();
            const auto horse_moves = horse->get_moves();
            const auto horse_hp = horse->get_hp();
            const auto start = who.get_stamina();
            capture("mounted");
            REQUIRE(who.attack_cost(who.primary_weapon()) == 56);
            REQUIRE(who.get_melee_stamina_cost(who.primary_weapon()) == 50);
            const auto roll = rng_scope{42};
            REQUIRE_FALSE(avatar_action::move(who, here, tripoint_rel_ms::east()));
            REQUIRE(who.bub_pos() == spot);
            REQUIRE(who.is_mounted());
            REQUIRE(foe->has_effect(efftype_id("hit_by_player")));
            REQUIRE(horse->get_moves() == horse_moves);
            REQUIRE(horse->get_hp() == horse_hp);
            REQUIRE(who.get_moves() == 44);
            REQUIRE(who.get_stamina() == start - 50);
            capture("attacked");
            const auto health = who.get_hp();
            who.set_moves(100);
            foe->set_moves(100);
            REQUIRE(foe->attack_at(spot));
            REQUIRE(foe->get_moves() == 0);
            REQUIRE(who.get_moves() == 100);
            REQUIRE(who.get_stamina() == start - 50);
            REQUIRE((who.get_hp() < health || who.dodge_roll() < 10));
            REQUIRE(horse->get_hp() == horse_hp);
            REQUIRE(horse->get_moves() == horse_moves);
            capture("defended");
        }
        SECTION("dismount refresh") {
            refresh();
            for (const auto& p : here.points_in_radius(spot, 1)) {
                if (p != spot && p != spot + point_west && p != foe->bub_pos()) {
                    here.ter_set(p, ter_id("t_wall"));
                }
            }
            const auto roll = rng_scope{23};
            who.forced_dismount();
            REQUIRE_FALSE(who.is_mounted());
            REQUIRE(who.bub_pos() == spot + point_west);
            REQUIRE(who.get_dodge_bonus() == -4);
            REQUIRE(who.dodge_roll() == 10);
            REQUIRE(who.get_moves() == -150);
            capture("fallen");
            who.process_turn();
            REQUIRE(who.get_dodge_bonus() == 0);
            REQUIRE(who.dodge_roll() == 30);
            capture("refreshed");
        }
        SECTION("direct mount projectiles") {
            refresh();
            direct_projectiles(*horse, *foe);
            capture("projectiles");
        }
        SECTION("direct mount hits") {
            refresh();
            // Only direct attacks on the horse can be redirected to the rider.
            // True damage isolates that choice from armor and block mitigation.
            const auto roll = rng_scope{42};
            auto rider_hits = 0;
            auto horse_hits = 0;
            for (auto i = 0; i < 16; ++i) {
                const auto before = horse->get_hp();
                const auto rider = who.get_hp();
                auto dealt = dealt_damage_instance{};
                horse->deal_melee_hit(foe, 10, false, damage_instance(DT_TRUE, 1), dealt);
                REQUIRE(dealt.total_damage() == 1);
                REQUIRE((before - horse->get_hp()) + (rider - who.get_hp()) == 1);
                horse_hits += before - horse->get_hp();
                rider_hits += rider - who.get_hp();
            }
            REQUIRE(horse_hits > 0);
            REQUIRE(rider_hits > 0);
            REQUIRE(who.is_mounted());
            capture("shared");
        }
    }
    SECTION("ordinary attack on foot") {
        capture("foot");
        const auto roll = rng_scope{42};
        REQUIRE_FALSE(avatar_action::move(who, here, tripoint_rel_ms::west()));
        REQUIRE(who.get_moves() == 44);
        REQUIRE(who.get_stamina() == who.get_stamina_max() - 50);
        REQUIRE(foe->has_effect(efftype_id("hit_by_player")));
        capture("foot_attack");
    }
}

/// Save both sides of a partial pour and the strict daily refill boundary.
/// Resume a second activity with a real tool reference and check that only
/// a work tie disappears when the wool is delivered.
TEST_CASE_METHOD(native_saves, "rusty_twilight_husbandry", "[.][crt_native_husbandry]") {
    prepare("CRT Shepherd", point(6, 6));
    const auto window = pet_menu_window{};
    auto& who = get_avatar();
    set_time(calendar::turn_zero + 12_hours);
    const auto start = calendar::turn;
    auto* const sheep = g->place_critter_at(mtype_id("mon_sheep"), who.bub_pos() + point_east);
    REQUIRE(sheep != nullptr);
    sheep->make_pet();
    sheep->unique_name = "Juniper";
    const auto milk = itype_id("milk_raw");
    const auto tied = efftype_id("tied");
    const auto shorn = efftype_id("sheared");
    REQUIRE(sheep->ammo.at(milk) == 5);
    // Leave room for the serving so "Consume it" needs no extra
    // confirmation about wasting food or drink.
    who.set_stored_kcal(who.max_stored_kcal() / 2);
    who.set_thirst(50);
    REQUIRE_FALSE(who.wear_item(item::spawn("backpack"), false));
    auto& bottle = who.i_add(item::spawn("bottle_plastic"));
    auto& tool = who.i_add(item::spawn("elec_shears"));
    tool.ammo_set(itype_id("battery"), 75);
    who.set_moves(100);
    disable_mapgen = false;
    const auto work = [&] {
        for (auto n = 0; n < 10; ++n) {
            who.set_moves(who.get_speed());
            who.activity->do_turn(who);
            calendar::turn += 1_turns;
            sheep->process_effects();
        }
        REQUIRE(who.activity->moves_left > 0);
        REQUIRE(who.activity->moves_left < who.activity->moves_total);
    };
    SECTION("milk") {
        capture("ready");
        pet_choice(*sheep, {"m"});
        REQUIRE(who.activity->id() == activity_id("ACT_MILK"));
        REQUIRE(who.activity->moves_total == 12000);
        REQUIRE(sheep->has_effect(tied));
        capture("milking");
        work();
        capture("milk_later");
        {
            const auto restore = restore_on_out_of_scope<bool>(test_mode);
            test_mode = false;
            queue_responses({"c", "\n"});
            activity_handlers::milk_finish(&*who.activity, &who);
        }
        REQUIRE(who.activity->is_null());
        REQUIRE_FALSE(sheep->has_effect(tied));
        REQUIRE_FALSE(bottle.contents.empty());
        REQUIRE(bottle.contents.front().typeId() == milk);
        REQUIRE(bottle.contents.front().charges == 2);
        REQUIRE(sheep->ammo.at(milk) == 3);
        capture("milked");
        set_time(start + 1_days);
        sheep->add_effect(efftype_id("well_fed"), 1_hours);
        sheep->refill_udders();
        REQUIRE(sheep->ammo.at(milk) == 3);
        capture("refill_limit");
        calendar::turn += 1_turns;
        sheep->refill_udders();
        REQUIRE(sheep->ammo.at(milk) == 7);
        capture("refilled");
    }
    // Finish through the real liquid picker. Measure only the transfer,
    // independent of the 12,000 moves spent on ACT_MILK itself.
    SECTION("unbottled milk") {
        pet_choice(*sheep, {"m"});
        REQUIRE(sheep->has_effect(tied));
        const auto finish = [&](int cost) {
            const auto restore = restore_on_out_of_scope<bool>(test_mode);
            test_mode = false;
            who.set_moves(100);
            activity_handlers::milk_finish(&*who.activity, &who);
            REQUIRE(who.get_moves() == 100 - cost);
            REQUIRE(who.activity->is_null());
            REQUIRE_FALSE(sheep->has_effect(tied));
            REQUIRE(bottle.contents.empty());
        };
        const auto destination = who.bub_pos() + point_south;
        const auto puddle = field_type_id("fd_milk");
        auto& here = get_map();
        REQUIRE(here.get_field_intensity(destination, puddle) == 0);
        const auto check_puddle = [&](int intensity) {
            REQUIRE(here.i_at(destination).empty());
            REQUIRE(here.get_field_intensity(destination, puddle) == intensity);
        };
        SECTION("drink a serving") {
            const auto roll = rng_scope{42};
            queue_responses({"e"});
            finish(250);
            REQUIRE(sheep->ammo.at(milk) == 4);
            capture("drank");
        }
        SECTION("empty the udder") {
            queue_responses({"g", "j"});
            finish(100);
            check_puddle(2);
            REQUIRE(sheep->ammo.at(milk) == 0);
            capture("poured");
        }
        SECTION("pour two") {
            // The amount starts at the full yield. Ctrl+U clears the
            // input before the digit is entered through the text popup.
            queue_responses({"G", "\x15", "2", "\n", "j"});
            finish(100);
            REQUIRE(sheep->ammo.at(milk) == 3);
            check_puddle(1);
            capture("poured_some");
        }
        SECTION("pour into a bathtub") {
            here.furn_set(destination, furn_id("f_bathtub"));
            REQUIRE(here.has_flag("LIQUIDCONT", destination));
            capture("basin_ready");
            queue_responses({"g", "j"});
            finish(100);
            const auto stack = here.i_at(destination);
            REQUIRE(stack.size() == 1);
            const auto* const portion = *stack.begin();
            REQUIRE(portion->typeId() == milk);
            REQUIRE(portion->charges == 5);
            REQUIRE(here.get_field_intensity(destination, puddle) == 0);
            REQUIRE(sheep->ammo.at(milk) == 0);
            capture("basin_milk");
        }
        SECTION("cancel the liquid prompt") {
            queue_responses({"\x1b"});
            finish(0);
            REQUIRE(sheep->ammo.at(milk) == 5);
            capture("cancelled_milk");
        }
    }
    SECTION("wool") {
        pet_choice(*sheep, {"S"});
        REQUIRE(who.activity->id() == activity_id("ACT_SHEAR"));
        REQUIRE(who.activity->moves_total == 60000);
        REQUIRE(sheep->has_effect(tied));
        REQUIRE(who.activity->targets.size() == 1);
        REQUIRE(&*who.activity->targets.front() == &tool);
        capture("shearing");
        work();
        REQUIRE(tool.ammo_remaining() == 75);
        capture("shear_later");
        activity_handlers::shear_finish(&*who.activity, &who);
        REQUIRE(who.activity->is_null());
        REQUIRE_FALSE(sheep->has_effect(tied));
        REQUIRE(sheep->get_effect_dur(shorn) == calendar::season_length());
        REQUIRE(tool.ammo_remaining() == 50);
        REQUIRE(
            std::ranges::count_if(
                get_map().i_at(who.bub_pos()),
                [](const auto* it) { return it->typeId() == itype_id("wool_staple"); })
            == 22);
        capture("shorn");
    }
    SECTION("manual tether") {
        who.i_add(item::spawn("rope_6"));
        pet_choice(*sheep, {"l", "2"});
        pet_choice(*sheep, {"t"});
        pet_choice(*sheep, {"S"});
        REQUIRE(who.activity->str_values.empty());
        capture("manual");
        activity_handlers::shear_finish(&*who.activity, &who);
        REQUIRE(sheep->has_effect(tied));
        REQUIRE(sheep->get_tied_item() != nullptr);
        REQUIRE(tool.ammo_remaining() == 50);
        capture("kept");
    }
}

/// Track a physical power cell through the actual menus, movement,
/// a frame strike, cockpit protection and an integrated laser shot.
TEST_CASE_METHOD(native_saves, "rusty_twilight_mechs", "[.][crt_native_mechs]") {
    prepare("CRT Pilot", point(6, 6));
    const auto window = pet_menu_window{};
    auto& who = get_avatar();
    auto& here = get_map();
    set_time(calendar::turn_zero + 12_hours);
    REQUIRE_FALSE(who.wear_item(item::spawn("backpack"), false));
    const auto origin = who.bub_pos();
    const auto add = [&](const auto& type) -> monster& {
        auto* const mech = g->place_critter_at(mtype_id(type), origin + point_east);
        REQUIRE(mech != nullptr);
        mech->make_pet();
        REQUIRE(mech->get_battery_item() == nullptr);
        return *mech;
    };
    const auto battery = [&](int amount) -> item& {
        auto& cell = who.i_add(item::spawn("huge_atomic_battery_cell"));
        cell.ammo_set(itype_id("battery"), amount);
        REQUIRE(cell.ammo_remaining() == amount);
        return cell;
    };
    who.set_moves(100);
    disable_mapgen = false;
    SECTION("recon") {
        auto& mech = add("mon_mech_recon");
        auto& cell = battery(90001);
        capture("empty");
        pet_choice(mech, {"x", "2"});
        REQUIRE(mech.get_battery_item() == &cell);
        capture("installed");
        who.mount_creature(mech);
        REQUIRE(who.is_mounted());
        REQUIRE(who.primary_weapon().typeId() == itype_id("recon_mech_laser"));
        REQUIRE(mech.check_mech_powered());
        REQUIRE(cell.ammo_remaining() == 90001);
        who.process_turn();
        capture("pilot");
        const auto step = [&](auto mode, const auto& delta, int cost) {
            who.set_moves(100);
            who.set_movement_mode(mode);
            const auto charge = cell.ammo_remaining();
            const auto from = who.bub_pos();
            REQUIRE(avatar_action::move(who, here, delta));
            REQUIRE(who.bub_pos() == from + delta);
            REQUIRE(mech.bub_pos() == who.bub_pos());
            REQUIRE(cell.ammo_remaining() == charge - cost);
        };
        step(CMM_WALK, tripoint_rel_ms::east(), 2);
        capture("walked");
        step(CMM_CROUCH, tripoint_rel_ms::west(), 1);
        capture("crouched");
        step(CMM_RUN, tripoint_rel_ms::east(), 3);
        who.set_movement_mode(CMM_WALK);
        capture("ran");
        SECTION("exit") {
            who.set_moves(100);
            {
                const auto restore = restore_on_out_of_scope<bool>(test_mode);
                test_mode = false;
                queue_responses({"h"});
                who.dismount();
            }
            REQUIRE_FALSE(who.is_mounted());
            REQUIRE(who.get_moves() == 0);
            REQUIRE(who.primary_weapon().is_null());
            REQUIRE(who.bub_pos() == origin + point_east);
            capture("exited");
            pet_choice(mech, {"x"});
            REQUIRE(mech.get_battery_item() == nullptr);
            REQUIRE(std::ranges::count(here.i_at(who.bub_pos()), &cell) == 1);
            REQUIRE(cell.ammo_remaining() == 89995);
            capture("removed");
        }
    }
    SECTION("combat") {
        auto& mech = add("mon_mech_combat");
        auto& cell = battery(149);
        pet_choice(mech, {"x", "2"});
        who.mount_creature(mech);
        REQUIRE(who.primary_weapon().gun_set_mode(gun_mode_id("AUTO")));
        capture("automatic");
        const auto roll = rng_scope{42};
        REQUIRE(ranged::fire_gun(who, who.bub_pos() + point_east, 10) == 2);
        REQUIRE(cell.ammo_remaining() == 49);
        capture("burst");
    }
    SECTION("attack") {
        auto& mech = add("mon_mech_recon");
        auto& cell = battery(90001);
        pet_choice(mech, {"x", "2"});
        who.mount_creature(mech);
        auto* const foe = g->place_critter_at(mtype_id("mon_zombie"), who.bub_pos() + point_east);
        REQUIRE(foe != nullptr);
        const auto roll = rng_scope{42};
        who.set_moves(100);
        const auto stamina = who.get_stamina();
        capture("contact");
        REQUIRE_FALSE(avatar_action::move(who, here, tripoint_rel_ms::east()));
        REQUIRE(who.get_moves() == 0);
        REQUIRE(who.get_stamina() == stamina);
        REQUIRE(cell.ammo_remaining() == 89999);
        capture("strike");
        const auto health = who.get_hp();
        const auto armor = mech.get_hp();
        for (auto i = 0; i < 16; ++i) {
            auto dealt = dealt_damage_instance{};
            mech.deal_melee_hit(foe, 10, false, damage_instance(DT_TRUE, 1), dealt);
            REQUIRE(dealt.total_damage() == 1);
        }
        direct_projectiles(mech, *foe);
        REQUIRE(who.get_hp() == health);
        REQUIRE(mech.get_hp() == armor - 32);
        REQUIRE(cell.ammo_remaining() == 89999);
        capture("protected");
    }
    // Use the installed item processor at both sides of the absolute
    // twelve-minute boundary. A full battery keeps its last charge time.
    SECTION("atomic battery clock") {
        auto& mech = add("mon_mech_lifter");
        auto& cell = battery(99701);
        const auto noon = calendar::turn;
        set_time(noon + 12_minutes - 1_turns);
        relic_funcs::process_recharge(cell, &who);
        REQUIRE(cell.get_var("relic_was_in_inventory", false));
        pet_choice(mech, {"x", "2"});
        REQUIRE(mech.get_battery_item() == &cell);
        mech.process_items();
        REQUIRE(cell.ammo_remaining() == 99701);
        capture("charge_before");
        set_time(noon + 12_minutes);
        mech.process_items();
        REQUIRE(cell.ammo_remaining() == 99901);
        REQUIRE(cell.get_var("last_relic_process", 0) == to_turn<int>(calendar::turn));
        capture("charge_tick");
        set_time(noon + 24_minutes);
        mech.process_items();
        REQUIRE(cell.ammo_remaining() == 100000);
        const auto full = to_turn<int>(calendar::turn);
        capture("charge_full");
        set_time(noon + 36_minutes);
        mech.process_items();
        REQUIRE(cell.ammo_remaining() == 100000);
        REQUIRE(cell.get_var("last_relic_process", 0) == full);
        capture("charge_idle");
    }
    // Use the lifter's actual launch velocity. A solid bulkhead and a
    // surviving second creature both stop the target on the near square.
    SECTION("hydraulic impact") {
        auto& mech = add("mon_mech_lifter");
        battery(70005);
        pet_choice(mech, {"x", "2"});
        who.mount_creature(mech);
        const auto first = who.bub_pos() + point_east;
        const auto contact = first + point_east;
        auto* const target = g->place_critter_at(mtype_id("mon_zombie_hulk"), first);
        REQUIRE(target != nullptr);
        // Keep the impacted bodies in place while the imported pilot
        // makes the three regular attacks before the hydraulic swing.
        target->set_speed_base(1);
        target->set_moves(0);
        const auto speed = 3 * mech.type->melee_dice * mech.type->melee_sides;
        REQUIRE(speed == 96);
        const auto health = target->get_hp();
        const auto roll = rng_scope{42};
        SECTION("wall") {
            here.ter_set(contact, ter_id("t_wall_bulkhead"));
            capture("wall_ready");
            g->fling_creature(target, 0_degrees, speed);
            REQUIRE(target->bub_pos() == first);
            REQUIRE(here.impassable(contact));
            const auto loss = health - target->get_hp();
            REQUIRE(loss >= 116);
            REQUIRE(loss <= 248);
            capture("wall_impact");
        }
        SECTION("two bodies") {
            auto* const other = g->place_critter_at(mtype_id("mon_zombie_hulk"), contact);
            REQUIRE(other != nullptr);
            REQUIRE(other->get_hp() == health);
            other->set_speed_base(1);
            other->set_moves(0);
            capture("collision_ready");
            g->fling_creature(target, 0_degrees, speed);
            REQUIRE(target->bub_pos() == first);
            REQUIRE(other->bub_pos() == contact);
            REQUIRE(target->get_hp() == other->get_hp());
            const auto loss = health - target->get_hp();
            REQUIRE(loss >= 188);
            REQUIRE(loss <= 380);
            capture("collision_impact");
        }
    }
    // Trace complete shots with a large bystander between the biollante
    // and a closed cockpit. Every glob must end on exactly one defender.
    SECTION("sap line of fire") {
        auto& mech = add("mon_mech_recon");
        battery(70005);
        pet_choice(mech, {"x", "2"});
        who.mount_creature(mech);
        const auto first = who.bub_pos() + point_east;
        auto* const middle = g->place_critter_at(mtype_id("mon_zombie_hulk"), first);
        auto* const spitter = g->place_critter_at(mtype_id("mon_biollante"), first + point_east);
        REQUIRE(middle != nullptr);
        REQUIRE(spitter != nullptr);
        const auto roll = rng_scope{42};
        const auto suppress = scoped_projectile_animation_suppression{};
        auto glob = projectile{};
        glob.speed = 1000;
        glob.range = 12;
        glob.impact = damage_instance(DT_TRUE, 1);
        glob.add_effect(ammo_effect_str_id("NO_DAMAGE_SCALING"));
        glob.add_effect(ammo_effect_str_id("APPLY_SAP"));
        const auto health = who.get_hp();
        const auto armor = mech.get_hp();
        const auto body = middle->get_hp();
        for (auto i = 0; i < 16; ++i) {
            const auto shot = projectile_attack(
                glob, spitter->bub_pos(), who.bub_pos(), dispersion_sources{}, spitter);
            REQUIRE(shot.hit_critter != nullptr);
            REQUIRE((shot.hit_critter == middle || shot.hit_critter == &mech));
            REQUIRE(shot.end_point == shot.hit_critter->bub_pos());
        }
        REQUIRE(who.get_hp() == health);
        REQUIRE(mech.get_hp() < armor);
        REQUIRE(middle->get_hp() < body);
        REQUIRE(armor - mech.get_hp() + body - middle->get_hp() == 16);
        REQUIRE(middle->has_effect(efftype_id("sap")));
        capture("intercepted");
    }
    SECTION("open cockpit") {
        auto& mech = add("mon_mech_lifter");
        auto& cell = battery(70005);
        pet_choice(mech, {"x", "2"});
        who.mount_creature(mech);
        REQUIRE(who.primary_weapon().is_null());
        auto* const foe = g->place_critter_at(mtype_id("mon_zombie"), who.bub_pos() + point_east);
        REQUIRE(foe != nullptr);
        capture("lifter");
        direct_projectiles(mech, *foe);
        REQUIRE(cell.ammo_remaining() == 70005);
        capture("exposed");
    }
}

/// Answer BN's own card prompt for a neutral robot. pet_choice cannot
/// reach it, because only game::examine opens mech_hack.
auto swipe_card(monster& robot, std::initializer_list<const char*> keys) -> bool {
    const auto restore = restore_on_out_of_scope<bool>(test_mode);
    test_mode = false;
    queue_responses(keys);
    return monexamine::mech_hack(robot);
}

/// Swipe a military card into a recon mech and an industrial card into a
/// cleaner bot through the real prompt. Save a refusal without the card,
/// each swipe, then a battery and a pilot, so CRT can compare the moves,
/// the cards left, `friendly` and the stored `pet` effect.
TEST_CASE_METHOD(native_saves, "rusty_twilight_robot_card", "[.][crt_native_robot_card]") {
    prepare("CRT Card", point(6, 6));
    const auto window = pet_menu_window{};
    auto& who = get_avatar();
    set_time(calendar::turn_zero + 12_hours);
    REQUIRE_FALSE(who.wear_item(item::spawn("backpack"), false));
    const auto origin = who.bub_pos();
    const auto pet = efftype_id("pet");
    const auto military = itype_id("id_military");
    const auto industrial = itype_id("id_industrial");
    const auto place = [&](const char* type) -> monster& {
        auto* const robot = g->place_critter_at(mtype_id(type), origin + point_east);
        REQUIRE(robot != nullptr);
        REQUIRE(robot->friendly == 0);
        REQUIRE_FALSE(robot->has_effect(pet));
        REQUIRE(robot->attitude_to(who) != Attitude::A_HOSTILE);
        return *robot;
    };
    who.set_moves(100);
    disable_mapgen = false;
    SECTION("military mech") {
        auto& mech = place("mon_mech_recon");
        who.i_add(item::spawn("id_industrial"));
        auto& cell = who.i_add(item::spawn("huge_atomic_battery_cell"));
        cell.ammo_set(itype_id("battery"), 90001);
        REQUIRE_FALSE(swipe_card(mech, {}));
        REQUIRE(who.get_moves() == 100);
        REQUIRE(mech.friendly == 0);
        capture("refused");
        who.i_add(item::spawn("id_military"));
        who.i_add(item::spawn("id_military"));
        capture("ready");
        REQUIRE(swipe_card(mech, {"Y"}));
        REQUIRE(who.get_moves() == 0);
        REQUIRE(who.amount_of(military) == 1);
        REQUIRE(who.amount_of(industrial) == 1);
        REQUIRE(mech.has_effect(pet));
        REQUIRE(mech.friendly == -1);
        REQUIRE(mech.get_battery_item() == nullptr);
        capture("swiped");
        who.set_moves(100);
        pet_choice(mech, {"x", "2"});
        REQUIRE(mech.get_battery_item() == &cell);
        capture("installed");
        // Capture before the next turn, whose move credit would hide the
        // boarding cost of mount_creature.
        who.mount_creature(mech);
        REQUIRE(who.is_mounted());
        REQUIRE(who.get_moves() == 0);
        capture("pilot");
    }
    SECTION("industrial bot") {
        auto& bot = place("mon_hazmatbot");
        who.i_add(item::spawn("id_industrial"));
        capture("bot_ready");
        REQUIRE(swipe_card(bot, {"Y"}));
        REQUIRE(who.get_moves() == 0);
        REQUIRE(who.amount_of(industrial) == 0);
        REQUIRE(bot.has_effect(pet));
        REQUIRE(bot.friendly == -1);
        capture("bot_swiped");
    }
}

/// Run whole turns for one monster in game::monmove's order: items, then
/// process_turn with the effect decay (src/game.cpp:6589-6595), then
/// actions while moves last (6898-6935). monster::move plans, decides and
/// executes one action with its special attack (src/monmove.cpp:1902-1917).
/// This order decides the turn on which paid friendship ends. pay_bot and
/// check_money_left change `friendly` without refiling the bot in the
/// creature tracker's faction map, so planning would log a missing faction
/// until a reload. Refile it before each action; no saved state changes.
auto run_turns(monster& z, int turns) -> void {
    auto& tracker = z.get_mapbuffer().creature_tracker();
    for (auto n = 0; n < turns; ++n) {
        calendar::turn += 1_turns;
        z.process_items();
        z.process_turn();
        while (z.moves > 0 && !z.is_dead()) {
            tracker.update_faction(z);
            z.move();
        }
    }
}

/// Buy grocery-bot friendship through BN's own menus, then let the real
/// monster loop count it down. Save one turn before and one turn after
/// the paid time ends, with and without bag contents, so CRT can compare
/// the cash left, the `pet` total, the paid time and the dropped items.
TEST_CASE_METHOD(native_saves, "rusty_twilight_pay_bot", "[.][crt_native_pay_bot]") {
    prepare("CRT Shopper", point(6, 6));
    const auto window = pet_menu_window{};
    auto& who = get_avatar();
    set_time(calendar::turn_zero + 12_hours);
    REQUIRE_FALSE(who.wear_item(item::spawn("backpack"), false));
    auto& small = who.i_add(item::spawn("cash_card", calendar::turn, 15));
    auto& large = who.i_add(item::spawn("cash_card", calendar::turn, 1000));
    REQUIRE(small.ammo_remaining() == 15);
    REQUIRE(large.ammo_remaining() == 1000);
    auto* const bot = g->place_critter_at(mtype_id("mon_grocerybot"), who.bub_pos() + point_east);
    REQUIRE(bot != nullptr);
    REQUIRE(bot->friendly == 0);
    const auto pet = efftype_id("pet");
    const auto paid = efftype_id("paid");
    who.set_moves(100);
    disable_mapgen = false;
    /// The first payment opens pay_bot directly, as game::examine does
    /// for a PAY_BOT without the `pet` effect. Ctrl+U clears the prefill.
    const auto first_payment = [&](const char* minutes) {
        const auto restore = restore_on_out_of_scope<bool>(test_mode);
        test_mode = false;
        queue_responses({"b", "\x15", minutes, "\n", "\n"});
        REQUIRE(monexamine::pay_bot(*bot));
        REQUIRE(who.get_moves() == 100);
    };
    SECTION("countdown") {
        capture("neutral");
        first_payment("2");
        REQUIRE(bot->friendly == -1);
        REQUIRE(bot->get_effect_dur(pet) == 2_minutes);
        REQUIRE(bot->get_effect_dur(paid) == 2_minutes);
        REQUIRE(small.ammo_remaining() + large.ammo_remaining() == 995);
        capture("paid");
        run_turns(*bot, 30);
        REQUIRE(bot->get_effect_dur(paid) == 90_turns);
        capture("paid_later");
        // A pet bot opens the pet menu, whose `f` row is pay_bot again.
        pet_choice(*bot, {"f", "b", "\x15", "1", "\n", "\n"});
        REQUIRE(bot->get_effect_dur(pet) == 3_minutes);
        REQUIRE(bot->get_effect_dur(paid) == 150_turns);
        REQUIRE(small.ammo_remaining() + large.ammo_remaining() == 985);
        capture("extended");
        run_turns(*bot, 150);
        REQUIRE(bot->friendly == -1);
        REQUIRE(bot->has_effect(pet));
        REQUIRE(bot->has_effect(paid));
        REQUIRE(bot->get_effect_dur(paid) == 0_turns);
        capture("last_turn");
        run_turns(*bot, 1);
        REQUIRE(bot->friendly == 0);
        REQUIRE_FALSE(bot->has_effect(pet));
        REQUIRE_FALSE(bot->has_effect(paid));
        capture("expired");
    }
    SECTION("bag") {
        REQUIRE_FALSE(static_cast<bool>(bot->set_storage_item(item::spawn("backpack"))));
        bot->add_item(item::spawn("rock"));
        bot->add_item(item::spawn("hammer"));
        REQUIRE(bot->has_effect(efftype_id("has_bag")));
        first_payment("1");
        capture("bag_paid");
        run_turns(*bot, 60);
        REQUIRE(bot->friendly == -1);
        REQUIRE(bot->has_effect(pet));
        REQUIRE(bot->has_effect(paid));
        REQUIRE(bot->get_effect_dur(paid) == 0_turns);
        capture("bag_last");
        const auto at = bot->bub_pos();
        run_turns(*bot, 1);
        REQUIRE(bot->friendly == 0);
        REQUIRE(bot->get_items().empty());
        REQUIRE(bot->get_storage_item() != nullptr);
        REQUIRE_FALSE(bot->has_effect(efftype_id("has_bag")));
        REQUIRE(bot->bub_pos() == at);
        REQUIRE(get_map().i_at(at).size() == 2);
        capture("bag_expired");
    }
}

/// Deactivate pets and friendly robots through BN's menus. Save each one
/// before and after, so CRT can compare every item on each square, the
/// inventory, the moves spent and that the robot is gone.
TEST_CASE_METHOD(native_saves, "rusty_twilight_robot_off", "[.][crt_native_robot_off]") {
    prepare("CRT Mechanic", point(6, 6));
    const auto window = pet_menu_window{};
    auto& who = get_avatar();
    set_time(calendar::turn_zero + 12_hours);
    REQUIRE_FALSE(who.wear_item(item::spawn("backpack"), false));
    const auto origin = who.bub_pos();
    const auto place = [&](const char* type) -> monster& {
        auto* const robot = g->place_critter_at(mtype_id(type), origin + point_east);
        REQUIRE(robot != nullptr);
        return *robot;
    };
    auto& here = get_map();
    const auto floor = [&](const tripoint_bub_ms& at, const char* type) {
        return std::ranges::count_if(here.i_at(at), [&](const auto* it) {
            return it->typeId() == itype_id(type);
        });
    };
    who.set_moves(1000);
    disable_mapgen = false;
    SECTION("hauler") {
        auto& hauler = place("mon_haulerbot");
        hauler.make_pet();
        REQUIRE(hauler.get_hp() == hauler.get_hp_max());
        REQUIRE_FALSE(static_cast<bool>(hauler.set_storage_item(item::spawn("backpack"))));
        hauler.add_item(item::spawn("rock"));
        hauler.add_item(item::spawn("hammer"));
        REQUIRE_FALSE(static_cast<bool>(hauler.set_armor_item(item::spawn("jacket_leather"))));
        REQUIRE_FALSE(static_cast<bool>(hauler.set_tied_item(item::spawn("rope_6"))));
        hauler.add_effect(efftype_id("leashed"), 1_turns);
        REQUIRE_FALSE(static_cast<bool>(hauler.set_tack_item(item::spawn("horse_tack"))));
        capture("hauler");
        pet_choice(hauler, {"D", "Y"}, 700);
        REQUIRE(g->critter_at<monster>(origin + point_east) == nullptr);
        REQUIRE(floor(origin, "rock") == 1);
        REQUIRE(floor(origin, "hammer") == 1);
        REQUIRE(floor(origin, "backpack") == 1);
        REQUIRE(floor(origin + point_east, "jacket_leather") == 1);
        REQUIRE(floor(origin + point_east, "bot_haulerbot") == 1);
        REQUIRE(who.amount_of(itype_id("rope_6")) == 1);
        REQUIRE(who.amount_of(itype_id("horse_tack")) == 1);
        capture("hauler_off");
    }
    SECTION("mech") {
        auto& mech = place("mon_mech_lifter");
        mech.make_pet();
        auto& cell = who.i_add(item::spawn("huge_atomic_battery_cell"));
        cell.ammo_set(itype_id("battery"), 70005);
        pet_choice(mech, {"x", "2"});
        REQUIRE(mech.get_battery_item() == &cell);
        capture("mech");
        pet_choice(mech, {"D", "Y"}, 100);
        REQUIRE(floor(origin, "huge_atomic_battery_cell") == 1);
        REQUIRE(floor(origin + point_east, "bot_mech_lifter") == 1);
        capture("mech_off");
    }
    SECTION("turret") {
        auto& turret = place("mon_turret_light");
        turret.friendly = -1;
        REQUIRE(turret.ammo.at(itype_id("9mmfmj")) == 90);
        capture("turret");
        pet_choice(turret, {"D", "Y"}, 100);
        REQUIRE(floor(origin + point_east, "bot_turret_light") == 1);
        REQUIRE(floor(origin + point_east, "9mmfmj") == 1);
        capture("turret_off");
    }
    SECTION("drone") {
        auto& drone = place("mon_grenade_hack");
        drone.friendly = -1;
        REQUIRE(drone.ammo.at(itype_id("grenade")) == 1);
        capture("drone");
        pet_choice(drone, {"D", "Y"}, 100);
        REQUIRE(floor(origin + point_east, "bot_grenade_hack") == 1);
        REQUIRE(floor(origin + point_east, "grenade") == 0);
        capture("drone_off");
    }
}

/// Use an inactive robot item through BN's own use path, as the `a`
/// command does once an item is chosen. A placed robot asks for a
/// direction, so queue its key; a `place_randomly` drone asks nothing.
auto deploy(item& bot, std::initializer_list<const char*> keys) -> void {
    const auto restore = restore_on_out_of_scope<bool>(test_mode);
    test_mode = false;
    queue_responses(keys);
    avatar_action::use_item(get_avatar(), &bot);
}

/// The only copy of `type` on a square, or null.
auto floor_item(const tripoint_bub_ms& at, const char* type) -> item* {
    auto stack = get_map().i_at(at);
    const auto found = std::ranges::find_if(stack, [&](const auto* it) {
        return it->typeId() == itype_id(type);
    });
    return found == stack.end() ? nullptr : *found;
}

/// The chicken walker and tripod have a second definition in obsoletion.
/// Check the flags BN actually loads before offering adjacent floor use.
TEST_CASE("rusty_twilight_robot_remote_use", "[crt]") {
    CHECK(item::spawn("bot_haulerbot")->has_flag(flag_ALLOWS_REMOTE_USE));
    CHECK(item::spawn("bot_chickenbot")->has_flag(flag_ALLOWS_REMOTE_USE));
    CHECK(item::spawn("bot_tripod")->has_flag(flag_ALLOWS_REMOTE_USE));
}

/// Turn robots off and use their items again through BN's own menus.
/// A hurt turret keeps its damage on the item and comes back with less
/// HP, a pet keeps SPAWN_FRIENDLY and its name, a wall refuses the robot
/// without spending time, and a drone finds the only free square itself.
/// Even a forced hostile turret takes the survivor's ammunition. Electronics
/// 6 and computer 6 beat every difficulty roll used here.
TEST_CASE_METHOD(native_saves, "rusty_twilight_robot_deploy", "[.][crt_native_robot_deploy]") {
    prepare("CRT Deployer", point(6, 6));
    const auto window = pet_menu_window{};
    auto& who = get_avatar();
    set_time(calendar::turn_zero + 12_hours);
    // The hostile case carries the 30 L turret before activating it.
    REQUIRE_FALSE(who.wear_item(item::spawn("backpack_hiking"), false));
    who.set_skill_level(skill_id("electronics"), 6);
    who.set_skill_level(skill_id("computer"), 6);
    const auto origin = who.bub_pos();
    const auto east = origin + point_east;
    const auto pet = efftype_id("pet");
    const auto nine = itype_id("9mmfmj");
    const auto place = [&](const char* type) -> monster& {
        auto* const robot = g->place_critter_at(mtype_id(type), east);
        REQUIRE(robot != nullptr);
        return *robot;
    };
    who.set_moves(1000);
    disable_mapgen = false;
    SECTION("turret") {
        auto& turret = place("mon_turret_light");
        turret.friendly = -1;
        turret.set_hp(15);
        who.i_add(item::spawn("9mmfmj", calendar::turn, 80));
        capture("turret_hurt");
        pet_choice(turret, {"D", "Y"}, 100);
        auto* const bot = floor_item(east, "bot_turret_light");
        REQUIRE(bot != nullptr);
        REQUIRE(bot->damage() == 2001);
        REQUIRE_FALSE(bot->has_flag(flag_SPAWN_FRIENDLY));
        REQUIRE(floor_item(east, "9mmfmj")->charges == 90);
        capture("turret_item");
        deploy(*bot, {"6"});
        auto* const back = g->critter_at<monster>(east);
        REQUIRE(back != nullptr);
        REQUIRE(back->get_hp() == 14);
        REQUIRE(back->friendly == -1);
        REQUIRE_FALSE(back->has_effect(pet));
        REQUIRE(back->ammo.at(nine) == 80);
        REQUIRE(who.charges_of(nine) == 0);
        REQUIRE(who.get_moves() == 800);
        REQUIRE(floor_item(east, "bot_turret_light") == nullptr);
        REQUIRE(floor_item(east, "9mmfmj")->charges == 90);
        capture("turret_back");
    }
    SECTION("hostile") {
        auto& bot = who.i_add(item::spawn("bot_turret_light"));
        bot.set_flag(flag_SPAWN_HOSTILE);
        who.i_add(item::spawn("9mmfmj", calendar::turn, 100));
        capture("hostile_item");
        deploy(bot, {"6"});
        const auto* const back = g->critter_at<monster>(east);
        REQUIRE(back != nullptr);
        REQUIRE(back->friendly == 0);
        REQUIRE_FALSE(back->has_effect(pet));
        REQUIRE(back->ammo.at(nine) == 90);
        REQUIRE(who.charges_of(nine) == 10);
        REQUIRE(who.get_moves() == 900);
        capture("hostile_back");
    }
    SECTION("hauler") {
        auto& hauler = place("mon_haulerbot");
        hauler.make_pet();
        hauler.unique_name = "Bolt";
        capture("hauler_named");
        pet_choice(hauler, {"D", "Y"}, 100);
        auto* const bot = floor_item(east, "bot_haulerbot");
        REQUIRE(bot != nullptr);
        REQUIRE(bot->damage() == 0);
        REQUIRE(bot->has_flag(flag_SPAWN_FRIENDLY));
        REQUIRE(bot->get_var("item_label", "") == "Bolt");
        capture("hauler_item");
        deploy(*bot, {"6"});
        auto* const back = g->critter_at<monster>(east);
        REQUIRE(back != nullptr);
        REQUIRE(back->get_hp() == back->get_hp_max());
        REQUIRE(back->friendly == -1);
        REQUIRE(back->has_effect(pet));
        REQUIRE(back->unique_name == "Bolt");
        REQUIRE(who.get_moves() == 800);
        capture("hauler_back");
    }
    SECTION("blocked") {
        auto& turret = place("mon_turret_light");
        turret.friendly = -1;
        pet_choice(turret, {"D", "Y"}, 100);
        get_map().ter_set(origin + point_west, ter_id("t_wall"));
        auto* const bot = floor_item(east, "bot_turret_light");
        REQUIRE(bot != nullptr);
        capture("blocked");
        deploy(*bot, {"4"});
        REQUIRE(g->critter_at<monster>(origin + point_west) == nullptr);
        REQUIRE(floor_item(east, "bot_turret_light") != nullptr);
        REQUIRE(who.get_moves() == 900);
        capture("blocked_after");
    }
    SECTION("drone") {
        for (const auto& d :
             {point_north, point_north_east, point_south_east, point_south, point_south_west,
              point_west, point_north_west}) {
            get_map().ter_set(origin + d, ter_id("t_wall"));
        }
        auto& bot = who.i_add(item::spawn("bot_grenade_hack"));
        capture("drone");
        deploy(bot, {});
        auto* const back = g->critter_at<monster>(east);
        REQUIRE(back != nullptr);
        REQUIRE(back->type->id == mtype_id("mon_grenade_hack"));
        REQUIRE(back->friendly == -1);
        REQUIRE(who.amount_of(itype_id("bot_grenade_hack")) == 0);
        REQUIRE(who.get_moves() == 940);
        capture("drone_back");
    }
}

/// Reload and unload a friendly turret's gun through BN's own menu. Save
/// a partial fill, a refusal when full, a full unload and a reload that
/// is then turned off, so CRT can compare the rounds on both sides.
TEST_CASE_METHOD(native_saves, "rusty_twilight_robot_reload", "[.][crt_native_robot_reload]") {
    prepare("CRT Loader", point(6, 6));
    const auto window = pet_menu_window{};
    auto& who = get_avatar();
    set_time(calendar::turn_zero + 12_hours);
    REQUIRE_FALSE(who.wear_item(item::spawn("backpack"), false));
    const auto origin = who.bub_pos();
    const auto east = origin + point_east;
    const auto nine = itype_id("9mmfmj");
    auto* const turret = g->place_critter_at(mtype_id("mon_turret_light"), east);
    REQUIRE(turret != nullptr);
    turret->friendly = -1;
    turret->ammo[nine] = 40;
    who.i_add(item::spawn("9mmfmj", calendar::turn, 80));
    who.set_moves(1000);
    disable_mapgen = false;
    capture("half");
    pet_choice(*turret, {"R"}, 100);
    REQUIRE(turret->ammo.at(nine) == 90);
    REQUIRE(who.charges_of(nine) == 30);
    capture("reloaded");
    pet_choice(*turret, {"R"}, 0);
    REQUIRE(turret->ammo.at(nine) == 90);
    capture("full");
    pet_choice(*turret, {"U"}, 100);
    REQUIRE_FALSE(turret->ammo.contains(nine));
    REQUIRE(who.charges_of(nine) == 120);
    capture("unloaded");
    pet_choice(*turret, {"R"}, 100);
    REQUIRE(turret->ammo.at(nine) == 90);
    REQUIRE(who.charges_of(nine) == 30);
    capture("reloaded_again");
    pet_choice(*turret, {"D", "Y"}, 100);
    REQUIRE(floor_item(east, "9mmfmj")->charges == 90);
    capture("reloaded_off");
}

/// Turn a turret off where its square cannot take the robot item. A
/// 10 L plant pot holds the rounds, which merge into the stack already
/// there, while the 30 L item goes to the first free square of BN's
/// spiral that is not NOITEM or SEALED. On lava, the item moves on and
/// the rounds are destroyed.
TEST_CASE_METHOD(native_saves, "rusty_twilight_robot_off_full", "[.][crt_native_robot_off_full]") {
    prepare("CRT Crowd", point(6, 6));
    const auto window = pet_menu_window{};
    auto& who = get_avatar();
    set_time(calendar::turn_zero + 12_hours);
    const auto at = who.bub_pos() + point_east;
    auto& here = get_map();
    auto* const turret = g->place_critter_at(mtype_id("mon_turret_light"), at);
    REQUIRE(turret != nullptr);
    turret->friendly = -1;
    who.set_moves(1000);
    disable_mapgen = false;
    SECTION("crowded") {
        here.furn_set(at, furn_id("f_indoor_plant"));
        here.furn_set(at + point_east, furn_id("f_no_item"));
        here.furn_set(at + point_south_east, furn_id("f_rubble"));
        here.add_item(at, item::spawn("9mmfmj", calendar::turn, 10));
        capture("crowded");
        pet_choice(*turret, {"D", "Y"}, 100);
        REQUIRE(floor_item(at, "bot_turret_light") == nullptr);
        REQUIRE(floor_item(at, "9mmfmj")->charges == 100);
        REQUIRE(here.i_at(at).size() == 1);
        REQUIRE(floor_item(at + point_south, "bot_turret_light") != nullptr);
        capture("crowded_off");
    }
    SECTION("lava") {
        here.ter_set(at, ter_id("t_lava"));
        capture("lava");
        pet_choice(*turret, {"D", "Y"}, 100);
        REQUIRE(here.i_at(at).empty());
        REQUIRE(floor_item(at + point_east, "bot_turret_light") != nullptr);
        REQUIRE(floor_item(at + point_east, "9mmfmj") == nullptr);
        capture("lava_off");
    }
}

/// A friendly turret and a hostile one both need two turns before the first
/// shot. Capture the remaining moves and the expiry of the targeting
/// effect. Compare a full burst with a single round and two firing lines.
TEST_CASE_METHOD(native_saves, "rusty_twilight_turret_fire", "[.][crt_native_turret_fire]") {
    prepare("CRT Gunner", point(6, 6));
    set_time(calendar::turn_zero + 12_hours);
    auto& who = get_avatar();
    const auto origin = who.bub_pos();
    const auto nine = itype_id("9mmfmj");
    const auto targeted = efftype_id("targeted");
    disable_mapgen = false;
    const auto place = [&](const auto& offset) -> monster& {
        auto* const turret = g->place_critter_at(mtype_id("mon_turret_light"), origin + offset);
        REQUIRE(turret != nullptr);
        turret->set_moves(0);
        turret->set_special_attack_cooldown("gun", 0);
        return *turret;
    };
    const auto target = [&](const auto& offset) -> monster& {
        auto* const hulk = g->place_critter_at(mtype_id("mon_zombie_hulk"), origin + offset);
        REQUIRE(hulk != nullptr);
        // Only the turret acts. The hulk is also unable to move in a CRT replay.
        hulk->add_effect(efftype_id("stunned"), 60_turns);
        REQUIRE(hulk->get_hp() == 480);
        return *hulk;
    };
    const auto shoot = [&](monster& turret, const std::string& prefix, int shots) -> void {
        get_map().build_map_cache(0);
        const auto rounds = turret.ammo.at(nine);
        capture(prefix + "_start");
        run_turns(turret, 1);
        REQUIRE(turret.moves == -100);
        REQUIRE(turret.get_effect_dur(targeted) == 8_turns);
        REQUIRE(turret.get_special_attack_cooldown("gun") == 1);
        REQUIRE(turret.ammo.at(nine) == rounds);
        capture(prefix + "_aim");
        run_turns(turret, 1);
        REQUIRE(turret.moves == 0);
        REQUIRE(turret.get_effect_dur(targeted) == 7_turns);
        REQUIRE(turret.get_special_attack_cooldown("gun") == 0);
        REQUIRE(turret.ammo.at(nine) == rounds);
        capture(prefix + "_ready");
        const auto roll = rng_scope{42};
        run_turns(turret, 1);
        REQUIRE(turret.moves == -50);
        REQUIRE(turret.ammo.at(nine) == rounds - shots);
        REQUIRE(turret.get_special_attack_cooldown("gun") == 1);
        REQUIRE(turret.has_effect(targeted));
        REQUIRE(to_turns<int>(turret.get_effect_dur(targeted)) == -4);
        capture(prefix + "_fired");
    };
    const auto hp = who.get_hp();
    SECTION("friendly burst") {
        auto& turret = place(point_east);
        turret.friendly = -1;
        auto& hulk = target(point(3, 0));
        shoot(turret, "friendly", 4);
        // Per-round rounding varies between 30 and 31 damage.
        REQUIRE(hulk.get_hp() >= 356);
        REQUIRE(hulk.get_hp() <= 360);
        REQUIRE(who.get_hp() == hp);
    }
    SECTION("hostile last round") {
        auto& turret = place(point(2, 0));
        turret.ammo[nine] = 1;
        shoot(turret, "hostile", 1);
        REQUIRE(who.get_hp() >= hp - 31);
        REQUIRE(who.get_hp() <= hp - 30);
        // BN tries to target again even after the last round.
        const auto after = who.get_hp();
        run_turns(turret, 1);
        REQUIRE(turret.get_effect_dur(targeted) == 8_turns);
        REQUIRE(turret.moves == -150);
        REQUIRE(who.get_hp() == after);
        capture("empty_aim");
    }
    SECTION("survivor in the line of fire") {
        auto& turret = place(point(2, 0));
        turret.friendly = -1;
        const auto& hulk = target(point_west);
        get_map().build_map_cache(0);
        capture("screened");
        run_turns(turret, 3);
        REQUIRE(!turret.has_effect(targeted));
        REQUIRE(turret.ammo.at(nine) == 90);
        REQUIRE(hulk.get_hp() == 480);
        REQUIRE(who.get_hp() == hp);
        capture("screened_wait");
    }
    SECTION("adjacent survivor") {
        auto& turret = place(point_east);
        turret.friendly = -1;
        // BN exempts the adjacent survivor from the friendly fire check.
        const auto& hulk = target(point(-2, 0));
        get_map().build_map_cache(0);
        capture("adjacent");
        const auto roll = rng_scope{42};
        run_turns(turret, 3);
        REQUIRE(turret.ammo.at(nine) == 86);
        // Per-round rounding varies between 30 and 31 damage.
        REQUIRE(hulk.get_hp() >= 356);
        REQUIRE(hulk.get_hp() <= 360);
        REQUIRE(who.get_hp() == hp);
        capture("adjacent_fired");
    }
}

/// Process the active tools at the landing square with a real BN clock.
/// Keep an exact damaged chassis, remaining rounds, bionic reserve and
/// positive friendly value for separate import and resumed-play checks.
TEST_CASE_METHOD(native_saves, "rusty_twilight_robot_pulses", "[.][crt_native_robot_pulses]") {
    prepare("CRT Pulses", point(6, 6));
    set_time(calendar::turn_zero + 12_hours);
    disable_mapgen = false;
    auto& who = get_avatar();
    who.add_bionic(bionic_id("bio_power_storage"));
    who.set_power_level(units::from_kilojoule(50));
    const auto origin = who.bub_pos();
    const auto at = origin + point_east;
    const auto nine = itype_id("9mmfmj");
    const auto place = [&](const char* id) -> monster& {
        auto* const actor = g->place_critter_at(mtype_id(id), at);
        REQUIRE(actor != nullptr);
        actor->set_moves(0);
        return *actor;
    };
    const auto detonate = [&](const std::string& id) -> void {
        auto& grenade = who.i_add(item::spawn(id));
        get_map().build_map_cache(0);
        capture(id + "_before");
        auto live = grenade.detach();
        live->convert(itype_id(id + "_act"));
        live->charges = 3;
        live->activate();
        const auto roll = rng_scope{0U};
        for (auto left = 3; left >= 0; --left) {
            set_time(calendar::turn + 1_turns);
            live = item::process(std::move(live), nullptr, origin + point_north, false, 1);
            if (left > 0) {
                REQUIRE(live);
                REQUIRE(live->charges == left);
            }
        }
        REQUIRE_FALSE(live);
    };
    SECTION("EMP returns only the original body and rounds") {
        auto& turret = place("mon_turret_light");
        turret.set_hp(15);
        turret.ammo[nine] = 17;
        turret.set_special_attack_enabled("gun", false);
        detonate("grenade_emp");
        REQUIRE(g->critter_at<monster>(at) == nullptr);
        const auto* const body = floor_item(at, "bot_turret_light");
        REQUIRE(body != nullptr);
        REQUIRE(body->damage() == 2001);
        const auto* const ammo = floor_item(at, "9mmfmj");
        REQUIRE(ammo != nullptr);
        REQUIRE(ammo->charges == 17);
        REQUIRE(units::to_joule(who.get_power_level()) == 33000);
        capture("emp_off");
    }
    SECTION("scrambled control expires without granting pet status") {
        auto& turret = place("mon_turret_light");
        turret.set_hp(15);
        turret.ammo[nine] = 17;
        turret.set_special_attack_enabled("gun", false);
        detonate("scrambler");
        REQUIRE(turret.friendly == 7);
        REQUIRE_FALSE(turret.has_effect(efftype_id("pet")));
        REQUIRE(turret.ammo.at(nine) == 17);
        REQUIRE(units::to_joule(who.get_power_level()) == 50000);
        capture("scrambled");
        run_turns(turret, 7);
        REQUIRE(turret.friendly == 0);
        capture("expired");
        turret.friendly = -1;
        explosion_handler::scrambler_blast(at);
        REQUIRE(turret.friendly == -1);
        capture("permanent");
    }
    SECTION("a larger robot can survive an EMP as a temporary ally") {
        auto& bot = place("mon_haulerbot");
        REQUIRE(bot.get_hp() == 120);
        capture("hauler_before");
        const auto roll = rng_scope{1013904226U};
        explosion_handler::emp_blast(at);
        REQUIRE(bot.get_hp() == 86);
        REQUIRE(bot.friendly == 24);
        capture("hauler_after");
    }
    SECTION("a temporarily friendly manhack closes on an enemy") {
        auto& here = get_map();
        for (auto y = -3; y <= 3; ++y) {
            for (auto x = -3; x <= 3; ++x) { here.ter_set(origin + point(x, y), ter_id("t_dirt")); }
        }
        here.build_map_cache(0);
        const auto roll = rng_scope{2654435761U};
        auto& drone = place("mon_manhack");
        drone.friendly = 60;
        auto* const enemy = g->place_critter_at(mtype_id("mon_zombie"), at + point(2, 0));
        REQUIRE(enemy != nullptr);
        enemy->set_moves(0);
        enemy->add_effect(efftype_id("stunned"), 60_turns);
        REQUIRE(enemy->get_hp() == 80);
        const auto survivor_hp = who.get_hp();
        capture("drone_ready");
        run_turns(drone, 1);
        REQUIRE(drone.bub_pos() == at + point_east);
        REQUIRE(drone.friendly > 0);
        REQUIRE(enemy->get_hp() < 80);
        REQUIRE(who.get_hp() == survivor_hp);
        capture("drone_hit");
    }
    SECTION("neither pulse converts an ordinary zombie") {
        auto& hulk = place("mon_zombie_hulk");
        explosion_handler::emp_blast(at);
        explosion_handler::scrambler_blast(at);
        REQUIRE(hulk.get_hp() == 480);
        REQUIRE(hulk.friendly == 0);
        capture("unaffected");
    }
}

} // namespace
#endif
