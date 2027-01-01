//! What a call is named on the screen: words and not the name of a function in the code.

/// Words that are written in capitals.
const SHORT: [&str; 8] = ["cpu", "ecs", "gpu", "ik", "lod", "ssao", "ui", "vfx"];

/// `Outdoor Light · Prepare` of `OutdoorLight::prepare`, and `Animation Update System` of
/// `<AnimationUpdateSystem as System>::run`, whose type says it all. What starts with a number, as
/// "5 calls", is no name.
pub(crate) fn plain_name(raw: &str) -> String {
    if raw.starts_with(|first: char| first.is_ascii_digit()) {
        return raw.to_string();
    }
    if let Some((system, _)) = raw.strip_prefix('<').and_then(|it| it.split_once(" as ")) {
        return words(system.rsplit("::").next().unwrap_or(system));
    }
    let parts = raw.split("::").filter(|part| !part.starts_with('{'));
    let parts: Vec<_> = parts.map(words).collect();
    parts.join(" · ")
}

/// `ecs_systems` and `EcsSystems` are both `ECS Systems`.
fn words(name: &str) -> String {
    let mut apart = String::new();
    let mut before = ' ';
    for letter in name.chars() {
        if letter == '_' {
            apart.push(' ');
        } else {
            if letter.is_uppercase() && before.is_lowercase() {
                apart.push(' ');
            }
            apart.push(letter);
        }
        before = letter;
    }
    let word = |word: &str| {
        if SHORT.contains(&word.to_lowercase().as_str()) {
            return word.to_uppercase();
        }
        let mut letters = word.chars();
        let first = letters.next().into_iter().flat_map(char::to_uppercase);
        first.chain(letters).collect()
    };
    let words: Vec<String> = apart.split_whitespace().map(word).collect();
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::plain_name;

    #[test]
    fn a_call_has_a_name_for_people() {
        for (raw, plain) in [
            (
                "<AnimationUpdateSystem as System>::run",
                "Animation Update System",
            ),
            ("<engine::AudioSystem as System>::run", "Audio System"),
            ("OutdoorLight::prepare", "Outdoor Light · Prepare"),
            ("App::render", "App · Render"),
            ("update::{{closure}}", "Update"),
            ("prepare_mesh_data", "Prepare Mesh Data"),
            ("ecs_systems", "ECS Systems"),
            ("main", "Main"),
            ("5 calls", "5 calls"),
        ] {
            assert_eq!(plain_name(raw), plain);
        }
    }
}
