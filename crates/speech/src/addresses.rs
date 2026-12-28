//! Puts right the words around an address that speech engines mishear the same way again and again:
//! "Tillery Maine, Cross 3, Hartford Drive" was "Tillery Lane, cross street Hartford Drive".

use regex::{Captures, Regex};
use std::sync::LazyLock;

/// "Cross 3," and "Crosstree Pine Road".
static CROSS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bCross ?-?(?:3|[Tt]hree|[Tt]ree)\b,?( (?:\d+,? )?[A-Z][a-z])").expect("regex"));
/// "Drive, Ross Street Pine Road": two street names in a row, where the first is no street.
static ROSS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([A-Za-z]{3},? )Ross Street( [A-Z][a-z]+(?: [A-Z][a-z]+)?,)").expect("regex"));
/// The kind of street right before its cross street.
static BEFORE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b([A-Z][a-z]+),? (Maine|Port|Rice|Rise|Courts),? ([Cc]ross [Ss]t(?:reet)?)\b").expect("regex"));
/// The kind of the cross street.
static AFTER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b([Cc]ross [Ss]t(?:reet|\.)?,? (?:\d+,? )?[A-Z][a-z]+(?: [A-Z][a-z]+)?),? Maine\b").expect("regex"));

pub(crate) fn put_right(text: &str) -> String {
    let text = CROSS.replace_all(text, "Cross Street,$1");
    let text = ROSS.replace_all(&text, "${1}Cross Street$2");
    let text = BEFORE.replace_all(&text, |c: &Captures| {
        // "1400 Port, Cross Street": then it's the name.
        let kind = match c[2].to_lowercase().as_str() { "maine" => "Lane", "rice" | "rise" => "Drive", _ => "Court" };
        format!("{} {kind}, {}", &c[1], &c[3])
    });
    AFTER.replace_all(&text, "$1 Lane").into_owned()
}

#[cfg(test)]
mod tests {
    use super::put_right as p;

    #[test]
    fn words_around_an_address() {
        assert_eq!(p("4200, Tillery, Maine, Cross Street, Fairgreen, Maine, Alpha, sick person"), "4200, Tillery Lane, Cross Street, Fairgreen Lane, Alpha, sick person");
        assert_eq!(p("701, Hartford Port, Cross Street, Tillery Drive"), "701, Hartford Court, Cross Street, Tillery Drive");
        assert_eq!(p("4200 Hartford Drive, Crosstree Fair Green Rd, service call"), "4200 Hartford Drive, Cross Street, Fair Green Rd, service call");
        assert_eq!(p("8100 Tillery Court, Cross 3, 4400, Marigold, Maine, investigation"), "8100 Tillery Court, Cross Street, 4400, Marigold Lane, investigation");
        assert_eq!(p("7600 Tillery Rise, Ross Street Hartford Place, chest pain"), "7600 Tillery Drive, Cross Street Hartford Place, chest pain");
    }

    #[test]
    fn real_ones_stay() {
        for said in ["Engine 5, 100 Ross Street, fire alarm", "Engine 5, Ross Street, Box Area 12", "The driver has a Maine license plate.", "4200 Port Street, Cross Street, Pine Road",
            "1400 Port, Cross Street, Pine Road", "Engine 5, cross 3 lanes of traffic", "Medic 7 to Holy Cross 3, bed 4"] {
            assert_eq!(p(said), said);
        }
    }
}
