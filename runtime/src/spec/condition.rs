//! A `when:` line: settings with `==` or `!=` and a value, joined by `and`. There is no or, two
//! unrelated cases are two rows.

use serde::Deserialize;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Condition {
    pub name: String,
    equal: bool,
    want: String,
}

impl Condition {
    pub fn holds(&self, get: impl Fn(&str) -> String) -> bool {
        (get(&self.name) == self.want) == self.equal
    }
}

/// Every condition must hold.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(try_from = "String")]
pub struct When(pub Vec<Condition>);

impl TryFrom<String> for When {
    type Error = String;

    fn try_from(s: String) -> Result<When, String> {
        let one = |s: &str| match s.split_whitespace().collect::<Vec<_>>()[..] {
            [name, op @ ("==" | "!="), want] => Ok(Condition {
                name: name.to_string(),
                equal: op == "==",
                want: want.to_string(),
            }),
            _ => Err(format!("{s:?} is not NAME == value or NAME != value")),
        };
        s.split(" and ")
            .map(one)
            .collect::<Result<_, _>>()
            .map(When)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_holds() {
        let when = When::try_from("X_DESKTOP != none and Y == true".to_string()).unwrap();
        let [x, y] = &when.0[..] else {
            panic!("{when:?}");
        };
        assert!(x.holds(|_| "gnome".into()) && !x.holds(|_| "none".into()));
        assert!(y.holds(|_| "true".into()) && !y.holds(|_| "".into()));
        for wrong in ["X_DESKTOP = none", "X_DESKTOP", "X == a b"] {
            assert!(When::try_from(wrong.to_string()).is_err(), "{wrong}");
        }
    }
}
