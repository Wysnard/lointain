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
    /// Its form asks for a card.
    pub card: bool,
    /// It is a search: it asks the site for a page, and changes nothing.
    pub search: bool,
    /// Return in a field with no button of its form's to press: how a message is sent.
    pub message: bool,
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
    "book", "reserve", "confirm", "order", "place", "complete", "finish", "finalize", "finalise", "submit", "subscribe", "renew", "upgrade", "start", "accept", "sign", "transfer", "withdraw", "bid",
    "réserver", "confirmer", "valider", "finaliser", "passer", "renouveler", "souscrire", "virer",
    "reservieren", "bestätigen", "abschließen", "überweisen", "verlängern",
    "reservar", "confirmar", "finalizar", "realizar", "hacer", "tramitar", "transferir", "renovar",
    "prenota", "conferma", "ordina", "completa", "invia ordine", "trasferisci", "rinnova",
];

/// What such a verb acts on when it matters.
#[rustfmt::skip]
const THINGS: &[&str] = &[
    "order", "booking", "reservation", "subscription", "membership", "plan", "payment", "purchase", "appointment", "ticket", "tickets", "trip", "flight", "trial", "contract", "transfer", "bid", "account",
    "commande", "réservation", "abonnement", "paiement", "achat", "rendez-vous", "billet", "voyage", "vol", "virement", "compte",
    "pedido", "reserva", "suscripción", "pago", "compra", "cita", "billete", "vuelo", "transferencia", "cuenta",
    "ordine", "prenotazione", "abbonamento", "pagamento", "acquisto", "biglietto", "viaggio", "volo", "bonifico",
    "bestellung", "buchung", "reservierung", "zahlung", "kauf", "termin", "konto", "vertrag", "überweisung",
];

/// Of [`BOOKS`], the verbs that matter with nothing beside them, or with anything.
#[rustfmt::skip]
const ALONE: &[&str] = &[
    "book", "reserve", "confirm", "subscribe", "submit", "transfer", "withdraw", "bid", "register", "sign up", "join now", "apply now", "get tickets", "enroll", "enrol",
    "réserver", "confirmer", "souscrire", "virer", "reservieren", "bestätigen", "überweisen",
    "reservar", "confirmar", "transferir", "prenota", "conferma", "ordina", "trasferisci",
];

/// Verbs that send or publish, at the start of a button's name.
#[rustfmt::skip]
const SENDS: &[&str] = &[
    "send", "post", "publish", "tweet", "reply", "share", "invite", "submit review", "submit comment", "make public",
    "envoyer", "publier", "répondre", "partager", "inviter", "soumettre",
    "senden", "absenden", "abschicken", "veröffentlichen", "posten", "antworten", "teilen", "einladen",
    "enviar", "publicar", "responder", "compartir", "invitar",
    "invia", "pubblica", "rispondi", "condividi", "invita",
];

/// Words that take something away: held on a link too, as sites put them there.
#[rustfmt::skip]
const UNDOES: &[&str] = &[
    "delete", "erase", "remove", "unsubscribe", "deactivate", "revoke", "terminate", "close account", "close my account", "close your account", "change password", "update password", "reset password",
    "supprimer", "effacer", "retirer", "se désabonner", "résilier", "clôturer", "désactiver mon compte", "changer le mot de passe",
    "löschen", "entfernen", "kündigen", "abbestellen", "stornieren", "konto schließen", "passwort ändern",
    "eliminar", "borrar", "quitar", "darse de baja", "cerrar cuenta", "anular", "cambiar contraseña",
    "elimina", "rimuovi", "cancella", "disdici", "chiudi account", "cambia password",
];

/// "Cancel" closes a dialog, except beside one of [`THINGS`].
const CANCELS: &[&str] = &["cancel", "annuler", "cancelar", "annulla", "abbrechen"];

/// What only the page's own view holds: taking it away, or agreeing to it, changes nothing.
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
    if any(said, PAYS) && !said.iter().any(|w| w == "monthly" || w == "yearly") {
        return Some(Risk::Pays);
    }
    if (any(said, UNDOES) && !of_the_page) || (any(said, CANCELS) && any(said, THINGS)) {
        return Some(Risk::Undoes);
    }
    // "Submit review" publishes; "Submit" alone may do anything.
    if starts(said, SENDS) && !of_the_page && !(said.len() == 2 && said[1] == "office") {
        return Some(Risk::Sends);
    }
    let verb = BOOKS.iter().filter_map(|v| find(said, v)).min();
    let acts_on = verb.is_some_and(|at| THINGS.iter().filter_map(|t| find(said, t)).any(|t| t > at));
    let alone = starts(said, ALONE) && !of_the_page && !(said.len() == 2 && matches!(said[1].as_str(), "review" | "reviews" | "club" | "shop" | "list"));
    (acts_on || alone).then_some(Risk::Pays)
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
    let found = named(&said)?;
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
    // A yes that says something else ("Keep it") is not a yes to the step.
    let label = tokens(yes);
    let means_yes = label.first().is_some_and(|w| ["yes", "ok", "okay", "oui", "ja", "sí", "si", "sì"].contains(&w.as_str())) || label.first() == first.first();
    let either = said.iter().any(|w| matches!(w.as_str(), "or" | "not" | "before" | "without" | "instead"));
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
            "Payment methods", "Orders", "Order by price", "Sent", "Details", "", "Save draft", "Start", "Finish later", "Pay monthly", "Complete", "Place",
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
        ] {
            assert_eq!(asked_for(q, yes), want, "{q} / {yes}");
        }
    }
}
