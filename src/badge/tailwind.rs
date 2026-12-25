use std::fmt::Write;

use super::style;

/// The classes that Tailwind 4 has renamed, with what they are called now.
const RENAMED: [(&str, &str); 3] = [("blur", "blur-[8px]"), ("ring", "ring-[3px]"), ("shadow-inner", "inset-shadow-sm")];
/// The other values that Tailwind 4 has changed.
const VALUES: &str = "--radius-sm: 0.125rem; --blur-sm: 4px; --drop-shadow-sm: 0 1px 1px rgb(0 0 0 / 0.05); \
                      --shadow-sm: 0 1px 2px 0 var(--tw-shadow-color, rgb(0 0 0 / 0.05)); --tw-ring-color: rgb(59 130 246 / 0.5)";
const SHADES: [&str; 11] = ["50", "100", "200", "300", "400", "500", "600", "700", "800", "900", "950"];
/// The colors of Tailwind 3, from the lightest shade to the darkest.
const COLORS: [(&str, &str); 22] = [
    (
        "slate",
        "f8fafc f1f5f9 e2e8f0 cbd5e1 94a3b8 64748b 475569 334155 1e293b 0f172a 020617",
    ),
    (
        "gray",
        "f9fafb f3f4f6 e5e7eb d1d5db 9ca3af 6b7280 4b5563 374151 1f2937 111827 030712",
    ),
    (
        "zinc",
        "fafafa f4f4f5 e4e4e7 d4d4d8 a1a1aa 71717a 52525b 3f3f46 27272a 18181b 09090b",
    ),
    (
        "neutral",
        "fafafa f5f5f5 e5e5e5 d4d4d4 a3a3a3 737373 525252 404040 262626 171717 0a0a0a",
    ),
    (
        "stone",
        "fafaf9 f5f5f4 e7e5e4 d6d3d1 a8a29e 78716c 57534e 44403c 292524 1c1917 0c0a09",
    ),
    (
        "red",
        "fef2f2 fee2e2 fecaca fca5a5 f87171 ef4444 dc2626 b91c1c 991b1b 7f1d1d 450a0a",
    ),
    (
        "orange",
        "fff7ed ffedd5 fed7aa fdba74 fb923c f97316 ea580c c2410c 9a3412 7c2d12 431407",
    ),
    (
        "amber",
        "fffbeb fef3c7 fde68a fcd34d fbbf24 f59e0b d97706 b45309 92400e 78350f 451a03",
    ),
    (
        "yellow",
        "fefce8 fef9c3 fef08a fde047 facc15 eab308 ca8a04 a16207 854d0e 713f12 422006",
    ),
    (
        "lime",
        "f7fee7 ecfccb d9f99d bef264 a3e635 84cc16 65a30d 4d7c0f 3f6212 365314 1a2e05",
    ),
    (
        "green",
        "f0fdf4 dcfce7 bbf7d0 86efac 4ade80 22c55e 16a34a 15803d 166534 14532d 052e16",
    ),
    (
        "emerald",
        "ecfdf5 d1fae5 a7f3d0 6ee7b7 34d399 10b981 059669 047857 065f46 064e3b 022c22",
    ),
    (
        "teal",
        "f0fdfa ccfbf1 99f6e4 5eead4 2dd4bf 14b8a6 0d9488 0f766e 115e59 134e4a 042f2e",
    ),
    (
        "cyan",
        "ecfeff cffafe a5f3fc 67e8f9 22d3ee 06b6d4 0891b2 0e7490 155e75 164e63 083344",
    ),
    (
        "sky",
        "f0f9ff e0f2fe bae6fd 7dd3fc 38bdf8 0ea5e9 0284c7 0369a1 075985 0c4a6e 082f49",
    ),
    (
        "blue",
        "eff6ff dbeafe bfdbfe 93c5fd 60a5fa 3b82f6 2563eb 1d4ed8 1e40af 1e3a8a 172554",
    ),
    (
        "indigo",
        "eef2ff e0e7ff c7d2fe a5b4fc 818cf8 6366f1 4f46e5 4338ca 3730a3 312e81 1e1b4b",
    ),
    (
        "violet",
        "f5f3ff ede9fe ddd6fe c4b5fd a78bfa 8b5cf6 7c3aed 6d28d9 5b21b6 4c1d95 2e1065",
    ),
    (
        "purple",
        "faf5ff f3e8ff e9d5ff d8b4fe c084fc a855f7 9333ea 7e22ce 6b21a8 581c87 3b0764",
    ),
    (
        "fuchsia",
        "fdf4ff fae8ff f5d0fe f0abfc e879f9 d946ef c026d3 a21caf 86198f 701a75 4a044e",
    ),
    (
        "pink",
        "fdf2f8 fce7f3 fbcfe8 f9a8d4 f472b6 ec4899 db2777 be185d 9d174d 831843 500724",
    ),
    (
        "rose",
        "fff1f2 ffe4e6 fecdd3 fda4af fb7185 f43f5e e11d48 be123c 9f1239 881337 4c0519",
    ),
];

/// Tells the painter, which knows Tailwind 4, the values that Tailwind 3 has for these classes.
pub fn theme(classes: &str) -> String {
    if classes.is_empty() {
        return String::new();
    }
    let mut theme = VALUES.to_owned();
    for (name, colors) in COLORS.iter().filter(|(name, _)| classes.contains(name)) {
        for (shade, color) in SHADES.iter().zip(colors.split(' ')) {
            write!(theme, "; --color-{name}-{shade}: #{color}").expect("a text takes everything");
        }
    }
    theme
}

/// Translates classes of Tailwind 3 for the painter. What the declarations of a badge may not say is left out here too.
pub fn classes(classes: &str) -> String {
    let classes: Vec<_> = classes
        .split_whitespace()
        .filter(|class| !style::names_a_file(class) && style::is_simple(class))
        .filter(|class| names_allowed_properties(class) && !names_many_tracks(class))
        .map(translated)
        .collect();
    classes.join(" ")
}

/// Whether a class asks for a grid of thousands of columns or rows. Each takes memory, even without anything in it.
fn names_many_tracks(class: &str) -> bool {
    let name = without_variants(class).1.trim_start_matches('-');
    let is_about_tracks = ["grid-cols-", "grid-rows-", "col-", "row-"]
        .iter()
        .any(|start| name.starts_with(start));
    let mut numbers = name.split(|char: char| !char.is_ascii_digit());
    is_about_tracks && numbers.any(|digits| digits.len() > 2)
}

/// Classes such as `[filter:blur(4px)]` name a property themselves. Others choose elements in the same place.
fn names_allowed_properties(class: &str) -> bool {
    let is_start = |at: usize| at == 0 || class[..at].ends_with([':', '!']);
    let mut brackets = class.match_indices('[').filter(|(at, _)| is_start(*at));
    brackets.all(|(at, _)| {
        let declaration = class[at + 1..].split_once(':');
        declaration.is_some_and(|(property, _)| style::may_change(property))
    })
}

fn without_variants(class: &str) -> (&str, &str) {
    class.split_at(class.rfind([':', '!']).map_or(0, |end| end + 1))
}

fn translated(class: &str) -> String {
    let (variants, name) = without_variants(class);
    let name = RENAMED
        .iter()
        .find(|(former, _)| *former == name)
        .map_or(name, |(_, current)| current);
    format!("{variants}{name}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_out_files() {
        assert_eq!(
            classes(" rounded  bg-[url(https://example.test/a.png)] mask-[URL(data:,)] bg-[\\75rl(data:,)] p-4"),
            "rounded p-4"
        );
    }

    #[test]
    fn leaves_out_what_declarations_may_not_say() {
        let blurs = |count| format!("filter-[{}]", "blur(9px)_".repeat(count));
        assert_eq!(classes(&blurs(8)), blurs(8));
        assert_eq!(classes(&blurs(9)), "");
        assert_eq!(classes(&format!("w-[{}]", "9".repeat(500))), "");
        let allowed = "[filter:blur(4px)] md:[padding-top:4px] ![color:red]";
        assert_eq!(classes(allowed), allowed);
        let grid = "grid md:grid-cols-12 row-span-2 -col-start-1";
        assert_eq!(classes(grid), grid);
        for class in [
            "grid-cols-1000000",
            "md:!grid-rows-[repeat(999,1fr)]",
            "col-span-1000",
            "-row-end-1000",
        ] {
            assert_eq!(classes(class), "", "{class}");
        }
        for class in ["[zoom:9]", "md:[zoom:9]", "![zoom:9]", "[--a:blur(9px)]", "[&_*]:blur", "[", "[]"] {
            assert_eq!(classes(class), "", "{class}");
        }
    }

    #[test]
    fn translates_renamed_classes() {
        assert_eq!(
            classes("ring ring-2 md:ring !shadow-inner shadow-lg"),
            "ring-[3px] ring-2 md:ring-[3px] !inset-shadow-sm shadow-lg"
        );
    }

    #[test]
    fn names_only_the_colors_in_use() {
        assert_eq!(theme(""), "");
        let theme = theme("bg-red-500 border-sky-950/50");
        for color in ["--color-red-50: #fef2f2", "--color-red-500: #ef4444", "--color-sky-950: #082f49"] {
            assert!(theme.contains(color), "{color}");
        }
        assert!(!theme.contains("blue"));
        assert!(COLORS.iter().all(|(_, colors)| colors.split(' ').count() == SHADES.len()));
    }
}
