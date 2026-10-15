//! Health logs as Markdown tables.

use std::collections::HashMap;

use chrono::{DateTime, Utc};

use super::collate;
use crate::api::{HealthData, HealthEntry, Id, MealData};
use crate::health::{format_clock, format_hours, pace_sec_per_km, sleep_hours};

/// Folder of the health files, at the root of a workspace export.
const HEALTH_DIR: &str = "Health";

const SLEEP_HEADER: [&str; 7] = [
    "Date", "Member", "Bedtime", "Wake", "Duration", "Quality", "Note",
];
const DIET_HEADER: [&str; 7] = [
    "Date",
    "Member",
    "Meal",
    "Description",
    "Calories",
    "Protein (g)",
    "Note",
];
const WORKOUTS_HEADER: [&str; 9] = [
    "Date",
    "Member",
    "Activity",
    "Duration",
    "Distance (km)",
    "Pace (min/km)",
    "Intensity",
    "Calories",
    "Note",
];

/// Table cells can't hold pipes or newlines.
fn cell(value: &str) -> String {
    value
        .replace('|', "\\|")
        .replace("\r\n", " ")
        .replace('\n', " ")
}

fn number(value: Option<i64>) -> String {
    value.map(|v| v.to_string()).unwrap_or_default()
}

/// `HH:MMZ`.
fn utc_time(t: DateTime<Utc>) -> String {
    t.format("%H:%MZ").to_string()
}

/// Like JS `String(Number(x.toFixed(2)))`: the exact value rounded to two decimals, halves
/// away from zero, without trailing zeros.
fn two_decimals(x: f64) -> String {
    // Only multiples of 1/8 sit exactly halfway, and x * 100 is exact for them.
    let eighths = x * 8.0;
    let rounded = if eighths.fract() == 0.0 && eighths % 2.0 != 0.0 {
        (x * 100.0).round() / 100.0
    } else {
        format!("{x:.2}").parse().unwrap_or(x)
    };
    rounded.to_string()
}

/// A meal of foods lists them with their amounts.
fn meal_description(meal: &MealData) -> String {
    if meal.items.is_empty() {
        return meal.description.clone();
    }
    meal.items
        .iter()
        .map(|i| format!("{} {} {}", i.name, i.amount, i.unit.as_str()))
        .collect::<Vec<_>>()
        .join(", ")
}

fn table(title: &str, header: &[&str], rows: &[Vec<String>]) -> String {
    if rows.is_empty() {
        return format!("# {title}\n\nNo entries.\n");
    }
    let mut lines = vec![
        format!("# {title}"),
        String::new(),
        format!("| {} |", header.join(" | ")),
        format!("| {} |", vec!["---"; header.len()].join(" | ")),
    ];
    lines.extend(rows.iter().map(|r| format!("| {} |", r.join(" | "))));
    format!("{}\n", lines.join("\n"))
}

/// Sleep, diet and workout logs as `(path, Markdown table)` under `Health/`, sorted by date,
/// member name and time of logging. Times are UTC; a member who left the workspace is
/// "Former member".
pub(super) fn render_health_markdown(
    entries: &[HealthEntry],
    member_names: &HashMap<Id, String>,
) -> Vec<(String, String)> {
    let name = |id: &Id| member_names.get(id).map_or("Former member", String::as_str);
    let mut sorted: Vec<&HealthEntry> = entries.iter().collect();
    sorted.sort_by(|a, b| {
        a.date
            .cmp(&b.date)
            .then_with(|| collate(name(&a.user_id), name(&b.user_id)))
            .then_with(|| a.created_at.cmp(&b.created_at))
    });

    let (mut sleep, mut diet, mut workouts) = (Vec::new(), Vec::new(), Vec::new());
    for e in sorted {
        let (date, member, note) = (e.date.to_string(), cell(name(&e.user_id)), cell(&e.note));
        match &e.data {
            HealthData::Sleep(s) => {
                let quality = s
                    .quality
                    .filter(|q| *q > 0)
                    .map(|q| format!("{q}/5"))
                    .unwrap_or_default();
                sleep.push(vec![
                    date,
                    member,
                    utc_time(s.bed_at),
                    utc_time(s.wake_at),
                    format_hours(sleep_hours(s)),
                    quality,
                    note,
                ]);
            }
            HealthData::Meal(m) => {
                diet.push(vec![
                    date,
                    member,
                    m.meal.as_str().into(),
                    cell(&meal_description(m)),
                    number(m.calories),
                    number(m.protein_g),
                    note,
                ]);
            }
            HealthData::Workout(w) => {
                let distance = w.distance_km.map(two_decimals).unwrap_or_default();
                let pace = pace_sec_per_km(w.duration_sec, w.distance_km)
                    .map(format_clock)
                    .unwrap_or_default();
                workouts.push(vec![
                    date,
                    member,
                    cell(&w.activity),
                    format_clock(w.duration_sec),
                    distance,
                    pace,
                    w.intensity.as_str().into(),
                    number(w.calories),
                    note,
                ]);
            }
        }
    }
    vec![
        (
            format!("{HEALTH_DIR}/Sleep.md"),
            table("Sleep", &SLEEP_HEADER, &sleep),
        ),
        (
            format!("{HEALTH_DIR}/Diet.md"),
            table("Diet", &DIET_HEADER, &diet),
        ),
        (
            format!("{HEALTH_DIR}/Workouts.md"),
            table("Workouts", &WORKOUTS_HEADER, &workouts),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{FoodUnit, Intensity, MealItem, MealType, Nutrients, SleepData, WorkoutData};

    fn id(n: u128) -> Id {
        Id::from_u128(n)
    }

    fn entry(user: u128, date: &str, note: &str, data: HealthData) -> HealthEntry {
        HealthEntry {
            id: Id::nil(),
            workspace_id: Id::nil(),
            user_id: id(user),
            date: date.parse().unwrap(),
            note: note.into(),
            created_at: "2026-10-09T08:00:00Z".parse().unwrap(),
            data,
        }
    }

    fn sleep(bed: &str, wake: &str, quality: Option<u8>) -> HealthData {
        HealthData::Sleep(SleepData {
            bed_at: bed.parse().unwrap(),
            wake_at: wake.parse().unwrap(),
            quality,
        })
    }

    fn workout(
        activity: &str,
        duration_sec: i64,
        distance_km: Option<f64>,
        intensity: Intensity,
        calories: Option<i64>,
    ) -> HealthData {
        HealthData::Workout(WorkoutData {
            activity: activity.into(),
            duration_sec,
            distance_km,
            intensity,
            calories,
        })
    }

    fn files(entries: &[HealthEntry], names: &[(u128, &str)]) -> HashMap<String, String> {
        let names = names
            .iter()
            .map(|(n, name)| (id(*n), name.to_string()))
            .collect();
        render_health_markdown(entries, &names)
            .into_iter()
            .collect()
    }

    #[test]
    fn one_table_per_kind_sorted_by_date_then_member() {
        let entries = [
            entry(
                2,
                "2026-10-10",
                "",
                workout("Run", 2400, Some(8.0), Intensity::High, Some(350)),
            ),
            entry(
                1,
                "2026-10-10",
                "",
                workout("Yoga", 1800, None, Intensity::Low, None),
            ),
            entry(
                1,
                "2026-10-09",
                "line one\nline two",
                HealthData::Meal(MealData {
                    meal: MealType::Lunch,
                    description: "Soup | bread".into(),
                    calories: None,
                    protein_g: Some(12),
                    items: vec![],
                }),
            ),
            entry(
                2,
                "2026-10-09",
                "",
                sleep("2026-10-08T23:30:00Z", "2026-10-09T07:00:00Z", None),
            ),
            entry(
                1,
                "2026-10-09",
                "",
                sleep("2026-10-08T22:00:00Z", "2026-10-09T06:00:00Z", Some(4)),
            ),
        ];
        let by = files(&entries, &[(1, "Ann"), (2, "Bob")]);
        assert_eq!(
            by["Health/Sleep.md"],
            [
                "# Sleep",
                "",
                "| Date | Member | Bedtime | Wake | Duration | Quality | Note |",
                "| --- | --- | --- | --- | --- | --- | --- |",
                "| 2026-10-09 | Ann | 22:00Z | 06:00Z | 8h | 4/5 |  |",
                "| 2026-10-09 | Bob | 23:30Z | 07:00Z | 7h 30m |  |  |",
                "",
            ]
            .join("\n")
        );
        assert!(
            by["Health/Diet.md"].contains(
                "| 2026-10-09 | Ann | lunch | Soup \\| bread |  | 12 | line one line two |"
            )
        );
        let workouts = &by["Health/Workouts.md"];
        assert!(workouts.contains("| Date | Member | Activity | Duration | Distance (km) | Pace (min/km) | Intensity | Calories | Note |"));
        assert!(workouts.contains("| 2026-10-10 | Ann | Yoga | 30:00 |  |  | low |  |  |"));
        assert!(workouts.contains("| 2026-10-10 | Bob | Run | 40:00 | 8 | 5:00 | high | 350 |  |"));
        assert!(workouts.find("Yoga") < workouts.find("Run"));
    }

    #[test]
    fn lists_the_foods_of_a_meal_with_their_amounts() {
        let per100 = Nutrients {
            kcal: 100.0,
            ..Default::default()
        };
        let item = |name: &str, brand: &str, amount| MealItem {
            food_id: None,
            name: name.into(),
            brand: brand.into(),
            unit: FoodUnit::G,
            amount,
            per100: per100.clone(),
        };
        let meal = MealData {
            meal: MealType::Lunch,
            description: "x".into(),
            calories: Some(450),
            protein_g: Some(32),
            items: vec![
                item("마일드 가슴살", "홀리닭", 110.0),
                item("신라면 건면", "농심", 97.0),
            ],
        };
        let by = files(
            &[entry(1, "2026-10-09", "", HealthData::Meal(meal))],
            &[(1, "Ann")],
        );
        assert!(by["Health/Diet.md"].contains(
            "| 2026-10-09 | Ann | lunch | 마일드 가슴살 110 g, 신라면 건면 97 g | 450 | 32 |  |"
        ));
    }

    #[test]
    fn says_so_when_a_kind_has_no_entries() {
        let files = render_health_markdown(&[], &HashMap::new());
        let paths: Vec<&str> = files.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(
            paths,
            ["Health/Sleep.md", "Health/Diet.md", "Health/Workouts.md"]
        );
        let contents: Vec<&str> = files.iter().map(|(_, c)| c.as_str()).collect();
        assert_eq!(
            contents,
            [
                "# Sleep\n\nNo entries.\n",
                "# Diet\n\nNo entries.\n",
                "# Workouts\n\nNo entries.\n"
            ]
        );
    }

    #[test]
    fn names_former_members_and_escapes_cells() {
        let entries = [entry(
            7,
            "2026-10-09",
            "a|b\r\nc",
            workout("Swim\nlaps", 60, None, Intensity::Medium, Some(0)),
        )];
        let by = files(&entries, &[]);
        assert!(by["Health/Workouts.md"].contains(
            "| 2026-10-09 | Former member | Swim laps | 1:00 |  |  | medium | 0 | a\\|b c |"
        ));
    }

    #[test]
    fn rounds_distances_like_to_fixed() {
        assert_eq!(two_decimals(8.0), "8");
        assert_eq!(two_decimals(10.1), "10.1");
        assert_eq!(two_decimals(5.125), "5.13");
        assert_eq!(two_decimals(0.375), "0.38");
        assert_eq!(two_decimals(1.115), "1.11");
        assert_eq!(two_decimals(2.675), "2.67");
        assert_eq!(two_decimals(42.195), "42.2");
    }
}
