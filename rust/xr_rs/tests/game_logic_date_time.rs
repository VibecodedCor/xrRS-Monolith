//! The game calendar against results of the engine's own C++ (`oracle/game_logic`).

use xr_rs::game_logic::date_time::{generate_time, split_time, DateTime};

fn date(p: &[u32]) -> DateTime {
    DateTime {
        years: p[0],
        months: p[1],
        days: p[2],
        hours: p[3],
        minutes: p[4],
        seconds: p[5],
        milliseconds: p[6],
    }
}

#[test]
fn golden() {
    let mut cases = 0;
    for line in include_str!("../oracle/game_logic/golden.txt").lines() {
        let (kind, numbers) = line.split_once(' ').unwrap();
        let n: Vec<u64> = numbers.split(' ').map(|x| x.parse().unwrap()).collect();
        let parts = |p: &[u64]| date(&p.iter().map(|&x| x as u32).collect::<Vec<_>>());
        match kind {
            "g" => assert_eq!(generate_time(&parts(&n[..7])), n[7], "{line}"),
            "s" => assert_eq!(split_time(n[0]), parts(&n[1..8]), "{line}"),
            _ => panic!("{line}"),
        }
        cases += 1;
    }
    assert!(cases > 300);
}

#[test]
fn keeps_the_mistakes_of_the_original() {
    let at = |y, m, d| split_time(generate_time(&date(&[y, m, d, 0, 0, 0, 0])));
    assert_eq!(at(2012, 2, 28), date(&[2012, 2, 28, 0, 0, 0, 0]));
    assert_eq!(at(2012, 2, 29), date(&[2012, 3, 1, 0, 0, 0, 0]));
    assert_eq!(at(2000, 12, 31), date(&[2001, 1, 1, 0, 0, 0, 0]));
}

#[test]
fn months_past_the_table_are_of_the_years_after() {
    let at = |y, m| generate_time(&date(&[y, m, 1, 0, 0, 0, 0]));
    assert_eq!(at(2012, 13), at(2013, 1));
    assert_eq!(at(2012, 14), at(2013, 2));
    assert_eq!(at(2012, 26), at(2014, 2));
    at(2012, u32::MAX);
}
