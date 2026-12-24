use super::litres;

/// What: the litres of the shortage message. Why: BN shows one decimal, and a
/// charge of water is 250 ml. How: convert charges to the shown text.
#[test]
fn litres_of_water_charges() {
    assert_eq!(litres(0), "0");
    assert_eq!(litres(24), "6");
    assert_eq!(litres(180), "45");
    assert_eq!(litres(10), "2.5");
    assert_eq!(litres(1), "0.3");
}
