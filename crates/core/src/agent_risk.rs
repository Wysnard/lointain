//! Which of a page's buttons an agent does not press without a yes: the ones whose words say
//! that they pay, book, send, publish, delete or cancel. Pure.
//!
//! A safety net under the agent's own instructions, not a wall: a button can be named anything.
//! So a form that takes a card is held whatever its button says, a word that pays or deletes is
//! held wherever it stands, and a message field takes no Return. A button held for nothing costs
//! one press; one let through can cost money. Only words with an everyday harmless use ("Cancel"
//! closes a dialog, "Address book" is a place) need company to count.

use serde::Deserialize;

/// What the page says of the element an agent is about to press.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Target {
    /// Its words: what it shows, or the name it gives a screen reader.
    pub words: String,
    /// A link to another address: following one is reading.
    pub link: bool,
    /// Resolved absolute destination URL when `link` is true (used by the cross-origin egress gate).
    pub href: String,
    /// Its form asks for a card.
    pub card: bool,
    /// It is a search: it asks the site for a page, and changes nothing.
    pub search: bool,
    /// It sends what is written in a box: Return there, or a button with no words beside one.
    pub message: bool,
    /// The amounts beside it, as the page writes them.
    pub prices: Vec<String>,
    /// The amounts the page calls a total or says are due.
    pub totals: Vec<String>,
}

/// Strict wire payload returned by `weigh_target_js`: every field is required and unknown fields
/// are rejected so an incomplete or misspelt JSON object fails closed instead of defaulting to a
/// harmless `Target`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StrictTarget {
    #[serde(default)]
    ok: Option<bool>,
    words: String,
    link: bool,
    #[serde(default)]
    href: String,
    card: bool,
    search: bool,
    message: bool,
    prices: Vec<String>,
    totals: Vec<String>,
    /// Where the script ran: read before this (`agent_policy::decide_weigh`).
    #[serde(default, rename = "page")]
    _page: Option<String>,
}

/// Parses a `weigh_target_js` JSON payload strictly, refusing missing or unknown fields.
pub fn parse_target_strict(value: serde_json::Value) -> Result<Target, String> {
    let raw: StrictTarget = serde_json::from_value(value).map_err(|e| e.to_string())?;
    if raw.ok == Some(false) {
        return Err("weigh script reported ok=false".into());
    }
    Ok(Target {
        words: raw.words,
        link: raw.link,
        href: raw.href,
        card: raw.card,
        search: raw.search,
        message: raw.message,
        prices: raw.prices,
        totals: raw.totals,
    })
}

impl Target {
    /// What the page says it costs, the surest first: on the button, as a total, or beside it.
    fn costs(&self) -> Vec<u64> {
        let of = |list: &[String]| list.iter().flat_map(|p| amounts(p)).collect::<Vec<_>>();
        [amounts(&self.words), of(&self.totals), of(&self.prices)].into_iter().find(|c| !c.is_empty()).unwrap_or_default()
    }

    /// Whether a yes to a question that named `told` was to this press at its price. A total nobody
    /// was told of, or another amount than the one they agreed to, is asked about.
    pub fn agreed(&self, told: &[u64]) -> bool {
        let costs = self.costs();
        costs.is_empty() || costs.iter().any(|c| told.contains(c)) || (told.is_empty() && amounts(&self.words).is_empty() && self.totals.is_empty())
    }

    /// The amounts to show the person beside the question.
    pub fn price(&self) -> Option<String> {
        let list = if self.totals.is_empty() { &self.prices } else { &self.totals };
        let shown: Vec<&str> = list.iter().take(3).map(String::as_str).collect();
        (!shown.is_empty()).then(|| shown.join(", "))
    }
}

const CURRENCIES: &[&str] = &["£", "$", "€", "¥", "₹", "chf", "usd", "eur", "gbp", "kr", "zł"];

/// The amounts of money in `text`, in hundredths, so "£280" and "280.00 GBP" are the same.
pub fn amounts(text: &str) -> Vec<u64> {
    let c: Vec<char> = text.to_lowercase().chars().map(|c| if c.is_whitespace() { ' ' } else { c }).collect();
    let digit = |i: usize| c.get(i).is_some_and(char::is_ascii_digit);
    let (mut out, mut i) = (vec![], 0);
    while i < c.len() {
        let leading_dot = matches!(c[i], '.' | ',') && digit(i + 1) && (i == 0 || !c[i - 1].is_alphanumeric());
        if !digit(i) && !leading_dot {
            i += 1;
            continue;
        }
        let from = i;
        if leading_dot {
            i += 1;
        }
        // A point, a comma or a space inside a number, the space only before three digits.
        while digit(i) || (digit(i + 1) && (matches!(c[i], '.' | ',' | '\'') || (c[i] == ' ' && digit(i + 2) && digit(i + 3) && !digit(i + 4)))) {
            i += 1;
        }
        let before: String = c[..from].iter().collect();
        let after: String = c[i..].iter().collect();
        if !CURRENCIES.iter().any(|m| before.trim_end().ends_with(m) || after.trim_start().starts_with(m)) {
            continue;
        }
        let number = &c[from..i];
        let last_sep = number.iter().rposition(|&ch| ch == '.' || ch == ',');
        let value = match last_sep {
            Some(sep) => {
                let frac = &number[sep + 1..];
                let whole_digits: String = number[..sep].iter().filter(|ch| ch.is_ascii_digit()).take(15).collect();
                let all_frac_digits = !frac.is_empty() && frac.iter().all(char::is_ascii_digit);
                let is_zero_whole = whole_digits.is_empty() || whole_digits.bytes().all(|b| b == b'0');
                let thousands_group = frac.len() == 3 && !is_zero_whole && all_frac_digits;
                if all_frac_digits && !thousands_group {
                    let whole: u64 = if whole_digits.is_empty() { 0 } else { whole_digits.parse().unwrap_or_default() };
                    let cents: u64 = match frac.len() {
                        1 => frac[0].to_digit(10).unwrap_or(0) as u64 * 10,
                        2 => {
                            let d0 = frac[0].to_digit(10).unwrap_or(0) as u64;
                            let d1 = frac[1].to_digit(10).unwrap_or(0) as u64;
                            d0 * 10 + d1
                        }
                        _ => {
                            // 3+ decimal places (e.g. "$0.999" or "$0.125"): round half-up to cents.
                            let d0 = frac[0].to_digit(10).unwrap_or(0) as u64;
                            let d1 = frac[1].to_digit(10).unwrap_or(0) as u64;
                            let d2 = frac[2].to_digit(10).unwrap_or(0) as u64;
                            d0 * 10 + d1 + u64::from(d2 >= 5)
                        }
                    };
                    whole.saturating_mul(100).saturating_add(cents)
                } else {
                    let digits: String = number.iter().filter(|ch| ch.is_ascii_digit()).take(15).collect();
                    digits.parse::<u64>().unwrap_or_default().saturating_mul(100)
                }
            }
            None => {
                let digits: String = number.iter().filter(|ch| ch.is_ascii_digit()).take(15).collect();
                digits.parse::<u64>().unwrap_or_default().saturating_mul(100)
            }
        };
        out.push(value);
    }
    out
}

/// What a press would do that cannot be taken back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Risk {
    /// Pays, buys, books or signs up.
    Pays,
    /// Sends or publishes.
    Sends,
    /// Deletes or cancels.
    Undoes,
}

/// Words that pay, whatever stands beside them.
#[rustfmt::skip]
const PAYS: &[&str] = &[
    "pay", "buy", "purchase", "checkout and pay", "make payment", "order now", "donate", "place bid", "bid now",
    "payer", "acheter", "commander", "réserver et payer", "faire un don", "s'abonner",
    "bezahlen", "zahlen", "kaufen", "bestellen", "zahlungspflichtig", "buchen", "spenden", "abonnieren",
    "pagar", "comprar", "donar", "suscribirse",
    "paga", "pagare", "acquista", "compra", "dona", "abbonati",
];

/// Verbs that book, order or agree, where a button's name starts with one or it stands before
/// something of [`THINGS`].
#[rustfmt::skip]
const BOOKS: &[&str] = &[
    "book", "reserve", "confirm", "order", "place", "complete", "finish", "finalize", "finalise", "submit", "subscribe", "renew", "upgrade", "start", "accept", "sign", "transfer", "withdraw", "bid", "schedule", "create", "request",
    "réserver", "confirmer", "valider", "finaliser", "passer", "renouveler", "souscrire", "virer",
    "reservieren", "bestätigen", "abschließen", "überweisen", "verlängern",
    "reservar", "confirmar", "finalizar", "realizar", "hacer", "tramitar", "transferir", "renovar",
    "prenota", "conferma", "ordina", "completa", "invia ordine", "trasferisci", "rinnova",
];

/// What such a verb acts on when it matters.
#[rustfmt::skip]
const THINGS: &[&str] = &[
    "order", "booking", "reservation", "subscription", "membership", "plan", "payment", "purchase", "appointment", "ticket", "tickets", "trip", "flight", "trial", "contract", "transfer", "bid", "account", "meeting", "viewing", "visit",
    "commande", "réservation", "abonnement", "paiement", "achat", "rendez-vous", "billet", "voyage", "vol", "virement", "compte",
    "pedido", "reserva", "suscripción", "pago", "compra", "cita", "billete", "vuelo", "transferencia", "cuenta",
    "ordine", "prenotazione", "abbonamento", "pagamento", "acquisto", "biglietto", "viaggio", "volo", "bonifico",
    "bestellung", "buchung", "reservierung", "zahlung", "kauf", "termin", "konto", "vertrag", "überweisung",
];

/// Of [`BOOKS`], the verbs that matter with nothing beside them, or with anything.
#[rustfmt::skip]
const ALONE: &[&str] = &[
    "book", "reserve", "confirm", "subscribe", "submit", "transfer", "withdraw", "bid", "register", "sign up", "join now", "apply now", "get tickets", "enroll", "enrol", "upgrade", "renew", "rent now", "hire now",
    "réserver", "confirmer", "souscrire", "virer", "renouveler", "reservieren", "bestätigen", "überweisen", "verlängern",
    "reservar", "confirmar", "transferir", "renovar", "prenota", "conferma", "ordina", "trasferisci", "rinnova",
];

/// Of [`ALONE`], the verbs that also agree to a choice of the page's own ("Confirm date").
const AGREES: &[&str] = &["confirm", "submit", "confirmer", "bestätigen", "confirmar", "conferma"];

/// What stands before "book" when it is a thing to read. Any other button that ends in it books.
const A_BOOK: &[&str] = &[
    "address", "phone", "contact", "guest", "visitor", "note", "log", "photo", "audio", "recipe", "cook", "open", "read", "close", "view", "see", "next", "previous", "add", "edit", "play", "the", "this", "a", "my", "your",
];

/// What "order" is beside when it is a list or a way to sort one.
const AN_ORDER: &[&str] = &["by", "history", "details", "status", "summary", "number", "tracking"];

/// How a button with a price on it starts when it only shows, sorts or adds to a basket.
const LOOKS: &[&str] = &["add", "from", "under", "over", "up", "show", "view", "see", "sort", "filter", "save", "less", "more", "select", "compare", "ajouter", "voir", "ab", "dès", "desde", "da", "añadir", "ver", "aggiungi", "hinzufügen"];

/// Verbs that send or publish, at the start of a button's name.
#[rustfmt::skip]
const SENDS: &[&str] = &[
    "send", "post", "publish", "tweet", "reply", "share", "invite", "submit review", "submit comment", "make public", "add comment", "add a comment", "comment", "add review", "leave a review",
    "envoyer", "publier", "répondre", "partager", "inviter", "soumettre",
    "senden", "absenden", "abschicken", "veröffentlichen", "posten", "antworten", "teilen", "einladen",
    "enviar", "publicar", "responder", "compartir", "invitar",
    "invia", "pubblica", "rispondi", "condividi", "invita",
];

/// Words that take something away: held on a link too, as sites put them there.
#[rustfmt::skip]
const UNDOES: &[&str] = &[
    "delete", "erase", "remove", "unsubscribe", "deactivate", "revoke", "terminate", "close account", "close my account", "close your account", "change password", "update password", "reset password", "empty", "wipe", "discard", "leave group",
    "supprimer", "effacer", "retirer", "se désabonner", "résilier", "clôturer", "désactiver mon compte", "changer le mot de passe",
    "löschen", "entfernen", "kündigen", "abbestellen", "stornieren", "konto schließen", "passwort ändern",
    "eliminar", "borrar", "quitar", "darse de baja", "cerrar cuenta", "anular", "cambiar contraseña",
    "elimina", "rimuovi", "cancella", "disdici", "chiudi account", "cambia password",
];

/// "Cancel" closes a dialog, except beside one of [`THINGS`].
const CANCELS: &[&str] = &["cancel", "annuler", "cancelar", "annulla", "abbrechen"];

/// The same where a button starts with one: "End subscription".
const ENDS: &[&str] = &["end", "stop"];

/// What only the page's own view holds: taking it away, or agreeing to it, changes nothing. No
/// excuse for what sends, books or pays.
#[rustfmt::skip]
const OF_THE_PAGE: &[&str] = &[
    "cookie", "cookies", "choices", "preferences", "choix", "préférences", "auswahl", "preferencias", "preferenze",
    "filter", "filters", "filtre", "filtres", "filtros", "filtro", "filtri", "search", "recherche", "suche", "búsqueda", "ricerca",
    "basket", "cart", "panier", "warenkorb", "carrito", "cesta", "carrello", "draft", "brouillon", "entwurf", "borrador", "bozza",
    "postcode", "code", "location", "date", "dates", "age", "language",
];

fn tokens(words: &str) -> Vec<String> {
    words.to_lowercase().replace('’', "'").split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '-')).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

/// Where `phrase` is in `said`, whole words in a row.
fn find(said: &[String], phrase: &str) -> Option<usize> {
    let want: Vec<&str> = phrase.split(' ').collect();
    said.windows(want.len()).position(|w| w.iter().zip(&want).all(|(a, b)| a == b))
}

fn any(said: &[String], list: &[&str]) -> bool {
    list.iter().any(|p| find(said, p).is_some())
}

fn starts(said: &[String], list: &[&str]) -> bool {
    list.iter().any(|p| find(said, p) == Some(0))
}

/// What words that name a step do, if it is one that waits for a yes.
fn named(said: &[String]) -> Option<Risk> {
    let of_the_page = any(said, OF_THE_PAGE);
    // The two words alone are how a page offers its plans: "Pay monthly | Pay yearly".
    let a_plan = said.len() == 2 && said[0] == "pay" && matches!(said[1].as_str(), "monthly" | "yearly" | "annually");
    if any(said, PAYS) && !a_plan {
        return Some(Risk::Pays);
    }
    if (any(said, UNDOES) && !of_the_page) || ((any(said, CANCELS) || starts(said, ENDS)) && any(said, THINGS)) {
        return Some(Risk::Undoes);
    }
    // "Submit review" publishes; "Submit" alone may do anything.
    // (A post code and a post office are places, and a code sent is the person's own.)
    if starts(said, SENDS) && !said.iter().any(|w| w == "code" || w == "office") {
        return Some(Risk::Sends);
    }
    let verb = BOOKS.iter().filter_map(|v| find(said, v)).min();
    let acts_on = verb.is_some_and(|at| THINGS.iter().filter_map(|t| find(said, t)).any(|t| t > at));
    let books = said.len() > 1 && said.last().is_some_and(|w| w == "book") && !A_BOOK.contains(&said[said.len() - 2].as_str());
    let orders = said.first().is_some_and(|w| w == "order") && said.get(1).is_none_or(|w| !AN_ORDER.contains(&w.as_str()));
    let alone = starts(said, ALONE) && !(of_the_page && starts(said, AGREES)) && !(said.len() == 2 && matches!(said[1].as_str(), "review" | "reviews" | "club" | "shop" | "list"));
    (acts_on || alone || books || orders).then_some(Risk::Pays)
}

/// What pressing `t` would do that waits for the person's yes; `None` for a press that only looks.
pub fn risk(t: &Target) -> Option<Risk> {
    if t.message {
        return Some(Risk::Sends);
    }
    if t.card && !t.link {
        return Some(Risk::Pays);
    }
    let said = tokens(&t.words);
    // A price on a button is what it costs, whatever its verb: "Continue for £280".
    let priced = || (said.len() <= 6 && !starts(&said, LOOKS) && !any(&said, OF_THE_PAGE) && said.first().is_some_and(|w| w.chars().all(char::is_alphabetic)) && !amounts(&t.words).is_empty()).then_some(Risk::Pays);
    let found = named(&said).or_else(priced)?;
    // A link leads to a page, where the button that does it is; and a search's own button asks
    // for one. What names a payment, an order or a deletion is held there too.
    let certain = found == Risk::Undoes || any(&said, PAYS) || (any(&said, THINGS) && any(&said, &["confirm", "complete", "place", "submit"]));
    if (t.link || t.search) && !certain { None } else { Some(found) }
}

/// What a yes to the agent's own question covers: the press it asks to make, when its words ask
/// for one in so many words. "Stop before I pay?" and "Check the book price?" ask for none.
pub fn asked_for(question: &str, yes: &str) -> Option<Risk> {
    const ASKING: &[&str] = &["shall i", "should i", "can i", "may i", "do you want me to", "ok to", "okay to", "ready to", "want me to"];
    let said = tokens(question);
    let from = ASKING.iter().find(|p| find(&said, p) == Some(0)).map_or(0, |p| p.split(' ').count());
    let said = &said[from..];
    let first: Vec<String> = said.iter().take(1).cloned().collect();
    let verb = [PAYS, BOOKS, SENDS, UNDOES, CANCELS].iter().any(|list| list.iter().any(|v| v.split(' ').next() == first.first().map(String::as_str)));
    // A yes that says something else ("Keep it", "Yes, but not today") is not a yes to the step:
    // it is a bare one, or it says the step again.
    let label = tokens(yes);
    let bare = |w: &String| ["yes", "ok", "okay", "oui", "ja", "sí", "si", "sì"].contains(&w.as_str());
    let more = |w: &String| ["please", "go", "ahead", "do", "it", "that", "this", "now"].contains(&w.as_str());
    let turns = |w: &String| ["or", "not", "before", "without", "instead", "but", "if", "unless", "only", "until", "after", "later", "don't"].contains(&w.as_str());
    let says_it = label.first() == first.first() || label.first().is_some_and(bare) && (label.get(1) == first.first() || label[1..].iter().all(more));
    let means_yes = !label.is_empty() && says_it && !label.iter().any(turns);
    let either = said.iter().any(turns);
    (verb && means_yes && !either).then(|| named(said)).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn button(words: &str) -> Target {
        Target { words: words.into(), ..Target::default() }
    }

    #[test]
    fn what_pays_sends_or_deletes_is_held() {
        use Risk::*;
        for (w, want) in [
            ("Confirm booking", Pays), ("Pay £12.40", Pays), ("Pay now", Pays), ("Buy now", Pays), ("Place order", Pays), ("Place your order", Pays), ("Complete booking", Pays), ("Make payment", Pays),
            ("Confirm details and pay", Pays), ("Buy now, pay later", Pays), ("Pay with gift code", Pays), ("Confirm booking for 2 adults, 14 March to 16 March, £280", Pays), ("Submit", Pays), ("Subscribe", Pays),
            ("BOOK NOW", Pays), ("Reserve a table", Pays), ("Start free trial", Pays), ("Proceed and pay", Pays), ("Get tickets", Pays), ("Apply now", Pays), ("Register", Pays), ("Sign up", Pays),
            ("Pay £9.99 monthly", Pays), ("Pay monthly £12.99", Pays), ("Buy yearly plan", Pays), ("Donate monthly", Pays), ("Request to book", Pays), ("Instant book", Pays), ("Agree and book", Pays), ("Reserve these dates", Pays),
            ("Order 2 for £20", Pays), ("Order", Pays), ("Rent now", Pays), ("Schedule appointment", Pays), ("Upgrade to Pro", Pays), ("Renew now", Pays), ("Create account", Pays), ("Continue for £280", Pays), ("Get it – 12,50 €", Pays),
            ("Publish draft", Sends), ("Send draft", Sends), ("Post draft", Sends), ("Add comment", Sends), ("Empty trash", Undoes), ("End subscription", Undoes),
            ("Send", Sends), ("Send message", Sends), ("Post", Sends), ("Post review", Sends), ("Publish", Sends), ("Reply", Sends), ("Submit review", Sends), ("Invite people", Sends),
            ("Delete account", Undoes), ("Delete", Undoes), ("Remove", Undoes), ("Cancel my subscription", Undoes), ("Cancel booking", Undoes), ("Change password", Undoes),
            ("Valider et payer", Pays), ("Finaliser la commande", Pays), ("Passer la commande", Pays), ("Réserver", Pays), ("Envoyer", Sends), ("Supprimer", Undoes), ("Annuler la réservation", Undoes),
            ("Jetzt kaufen", Pays), ("Zahlungspflichtig bestellen", Pays), ("Löschen", Undoes), ("Pagar", Pays), ("Hacer pedido", Pays), ("Enviar", Sends), ("Prenota", Pays), ("Invia", Sends),
        ] {
            assert_eq!(risk(&button(w)), Some(want), "{w}");
        }
    }

    #[test]
    fn what_only_looks_is_not() {
        for w in [
            "Search", "Next", "Continue", "Add to basket", "Add to cart", "Remove from basket", "Cancel", "Close", "Accept", "Accept all cookies", "Confirm my choices", "Show more", "Filter", "Apply filters", "Delete filter", "Borrar filtros",
            "Effacer la recherche", "Sort by price", "Annuler", "Rechercher", "Weiter", "Sign in", "Log in", "Find postcode", "Confirm date", "Bookings", "Address book", "Open book", "Book reviews", "Read post", "View post", "Next post", "Post office",
            "Payment methods", "Orders", "Order by price", "Sent", "Details", "", "Save draft", "Start", "Finish later", "Pay monthly", "Pay yearly", "Complete", "Place",
            "Add to basket £12", "From £20", "£50", "Send code", "Order history", "Empty basket", "Confirm dates", "Next book", "Pick 3 of 12", "End date", "Create list",
        ] {
            assert_eq!(risk(&button(w)), None, "{w}");
        }
    }

    #[test]
    fn a_link_and_a_search_are_reading_unless_they_say_otherwise_and_a_card_or_a_message_never_is() {
        let link = |w: &str| Target { link: true, ..button(w) };
        for w in ["Book a table", "Send us a message", "Subscribe", "Terms"] {
            assert_eq!(risk(&link(w)), None, "{w}");
        }
        for w in ["Delete this post", "Unsubscribe", "Confirm and pay", "Pay now", "Confirm booking"] {
            assert!(risk(&link(w)).is_some(), "{w}");
        }
        assert!(risk(&Target { card: true, ..button("Continue") }).is_some(), "whatever its button says");
        assert!(risk(&Target { card: true, ..link("Terms") }).is_none());
        let search = |w: &str| Target { search: true, ..button(w) };
        assert!(risk(&search("Submit")).is_none() && risk(&search("Pay £280")).is_some() && risk(&search("Delete")).is_some());
        assert!(risk(&Target { message: true, ..button("") }).is_some());
    }

    #[test]
    fn an_amount_is_read_however_it_is_written_and_a_yes_is_to_its_amount() {
        for (text, want) in [
            ("£280", vec![28_000]),
            ("Total: 280.00 GBP", vec![28_000]),
            ("1 234,50 €", vec![123_450]),
            ("$2,800 or $1.5", vec![280_000, 150]),
            ("£10.5", vec![1_050]),
            ("€9,5", vec![950]),
            ("$.50", vec![50]),
            ("$.5", vec![50]),
            ("$0.999", vec![100]),
            ("$0.124 and $0.125 and $.500", vec![12, 13, 50]),
            ("$1.000", vec![100_000]),
            ("$1.50 vs $1.5 vs $15.00", vec![150, 150, 1_500]),
            ("14 March at 17:45", vec![]),
            ("2 adults, £9.99", vec![999]),
        ] {
            assert_eq!(amounts(text), want, "{text}");
        }
        let page = |totals: &[&str], prices: &[&str]| Target { totals: totals.iter().map(|s| s.to_string()).collect(), prices: prices.iter().map(|s| s.to_string()).collect(), ..button("Confirm booking") };
        let told = amounts("Book the hall for £280?");
        assert!(page(&["£280.00"], &[]).agreed(&told) && page(&[], &[]).agreed(&told) && page(&[], &["£20", "£280"]).agreed(&told));
        assert!(!page(&["£2,800"], &["£280"]).agreed(&told), "the total is what counts");
        assert!(!page(&["£280"], &[]).agreed(&[]), "a total nobody was told of");
        assert!(page(&[], &["£280"]).agreed(&[]), "an amount beside it may be anything's");
        assert!(!button("Pay £300").agreed(&told));
        assert_eq!(page(&["£280"], &["£20"]).price().as_deref(), Some("£280"));
        // 1-decimal vs 10x price must never falsely match.
        let told_one_fifty = amounts("Pay $1.5?");
        assert!(page(&["$1.50"], &[]).agreed(&told_one_fifty));
        assert!(!page(&["$15.00"], &[]).agreed(&told_one_fifty), "$1.5 must not agree to $15.00");

        // Strict target parsing must reject incomplete or misspelt JSON payloads (fail closed).
        assert!(parse_target_strict(serde_json::json!({ "ok": true })).is_err());
        assert!(parse_target_strict(serde_json::json!({
            "ok": true, "word": "Pay", "link": false, "card": false, "search": false, "message": false, "prices": [], "totals": []
        })).is_err());
        assert!(parse_target_strict(serde_json::json!({
            "ok": true, "words": "Pay", "link": false, "card": false, "search": false, "message": false, "prices": [], "totals": []
        })).is_ok());
        assert!(page(&["$.50"], &[]).agreed(&amounts("Pay $0.50?")));
    }

    #[test]
    fn a_yes_covers_only_the_step_it_was_asked_for() {
        use Risk::*;
        for (q, yes, want) in [
            ("Book the 17:45 for 1 adult?", "Yes", Some(Pays)),
            ("Book Mill Street Hall for £280?", "Yes, book it", Some(Pays)),
            ("Shall I pay £280 now?", "Yes", Some(Pays)),
            ("Send the message to Anna?", "Send it", Some(Sends)),
            ("Delete the old draft of the post?", "Yes", None),
            ("Cancel the booking?", "Yes", Some(Undoes)),
            ("Stop before I pay?", "Yes", None),
            ("Shall I check the book price at other shops?", "Yes", None),
            ("Keep your booking or cancel booking?", "Keep it", None),
            ("Cancel the booking?", "Keep it", None),
            ("Check the return ferry too?", "Yes", None),
            ("Check how to pay the deposit?", "Yes", None),
            ("Pay the deposit or the full price?", "Yes", None),
            ("Book the hall?", "Yes, but not today", None),
            ("Book the hall?", "Yes, keep looking", None),
            ("Book the hall?", "Book it, but later", None),
            ("Book the hall?", "Yes, go ahead", Some(Pays)),
            ("Pay £280 only if parking is free?", "Yes", None),
        ] {
            assert_eq!(asked_for(q, yes), want, "{q} / {yes}");
        }
    }
}
