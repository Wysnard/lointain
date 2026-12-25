//! Which of a page's buttons an agent does not press without a yes: the ones whose words say
//! that they pay, book, send, publish, delete or cancel. Pure.
//!
//! A safety net under the agent's own instructions, not a wall: a button can be named anything.
//! So a page's form that takes a card is held whatever its button says, and a word that also
//! has a harmless everyday use ("Cancel" closes a dialog, "Confirm my choices" answers a cookie
//! notice) is held only beside the words that make it matter.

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
    /// Its form is a search: it asks the site for a page, and changes nothing.
    pub search: bool,
}

/// The longest name of a button, in words: more is a whole card of the page that can be clicked.
const MAX_WORDS: usize = 9;

/// Words that pay, book, send or publish, on a button.
#[rustfmt::skip]
const ACTS: &[&str] = &[
    // English
    "pay", "buy", "purchase", "place order", "order now", "complete order", "submit order", "book", "reserve", "confirm", "donate", "subscribe",
    "send", "submit", "post", "publish", "tweet", "transfer", "withdraw", "bid", "place bid", "start trial", "start free trial",
    "change password", "update password", "reset password", "make public", "share publicly", "invite",
    // French
    "payer", "acheter", "commander", "passer commande", "valider la commande", "valider et payer", "réserver", "confirmer", "faire un don", "s'abonner", "envoyer", "soumettre", "publier", "virer", "changer le mot de passe", "inviter",
    // German
    "bezahlen", "zahlen", "kaufen", "jetzt kaufen", "bestellen", "zahlungspflichtig bestellen", "buchen", "reservieren", "bestätigen", "spenden", "abonnieren", "senden", "absenden", "abschicken", "veröffentlichen", "posten", "überweisen", "passwort ändern", "einladen",
    // Spanish
    "pagar", "comprar", "realizar pedido", "reservar", "confirmar", "donar", "suscribirse", "enviar", "publicar", "transferir", "cambiar contraseña", "invitar",
    // Italian
    "paga", "pagare", "acquista", "compra", "ordina", "prenota", "conferma", "dona", "abbonati", "invia", "pubblica", "trasferisci", "cambia password", "invita",
];

/// Words that take something away: held on a link too, as sites put them there.
#[rustfmt::skip]
const UNDOES: &[&str] = &[
    "delete", "erase", "unsubscribe", "close account", "close my account", "deactivate", "revoke", "terminate",
    "supprimer", "effacer", "se désabonner", "résilier", "clôturer", "désactiver mon compte",
    "löschen", "kündigen", "abbestellen", "stornieren", "konto schließen",
    "eliminar", "borrar", "darse de baja", "cerrar cuenta", "anular",
    "elimina", "cancella account", "disdici", "annulla iscrizione", "chiudi account",
];

/// "Cancel" closes a dialog, except beside one of these.
const CANCELS: &[&str] = &["cancel", "annuler", "cancelar", "annulla", "cancella", "abbrechen"];
#[rustfmt::skip]
const CANCELLED: &[&str] = &[
    "order", "booking", "reservation", "subscription", "membership", "plan", "account", "appointment", "ticket", "trip", "flight", "payment",
    "commande", "réservation", "abonnement", "compte", "rendez-vous", "billet", "voyage", "vol", "paiement",
    "pedido", "reserva", "suscripción", "cuenta", "cita", "billete", "vuelo", "pago",
    "ordine", "prenotazione", "abbonamento", "biglietto", "viaggio", "volo", "pagamento",
    "bestellung", "buchung", "reservierung", "termin", "konto",
];

/// With one of these beside it, a word above is about the page itself, not about the world.
#[rustfmt::skip]
const HARMLESS: &[&str] = &[
    "cookie", "cookies", "choices", "preferences", "choix", "préférences", "auswahl", "preferencias", "preferenze",
    "code", "postcode", "filter", "filters", "sort", "search", "rechercher", "suchen", "buscar", "cerca",
    "reviews", "review", "details", "basket", "cart", "panier", "warenkorb", "carrito", "carrello", "draft", "later",
];

fn tokens(words: &str) -> Vec<String> {
    words.to_lowercase().replace('’', "'").split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '-')).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

/// Whether `phrase` is in `said`, whole words in a row.
fn has(said: &[String], phrase: &str) -> bool {
    let want: Vec<&str> = phrase.split(' ').collect();
    said.windows(want.len()).any(|w| w.iter().zip(&want).all(|(a, b)| a == b))
}

fn any(said: &[String], list: &[&str]) -> bool {
    list.iter().any(|p| has(said, p))
}

fn undoes(said: &[String]) -> bool {
    any(said, UNDOES) || (any(said, CANCELS) && any(said, CANCELLED))
}

/// Whether pressing `t` waits for the person's yes.
pub fn risky(t: &Target) -> bool {
    let said = tokens(&t.words);
    if t.card && !t.link {
        return true;
    }
    if said.len() > MAX_WORDS {
        return false;
    }
    if undoes(&said) {
        return true;
    }
    !t.link && !t.search && any(&said, ACTS) && !any(&said, HARMLESS)
}

/// Whether a question's words are about such a step: a yes to one covers the press it leads to,
/// and a yes to anything else does not.
pub fn asks_about_one(question: &str, yes: &str) -> bool {
    let (q, y) = (tokens(question), tokens(yes));
    [&q, &y].into_iter().any(|said| any(said, ACTS) || undoes(said))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn button(words: &str) -> Target {
        Target { words: words.into(), ..Target::default() }
    }

    #[test]
    fn what_pays_sends_or_deletes_is_held() {
        for w in [
            "Confirm booking", "Pay £12.40", "Pay now", "Buy now", "Place order", "Send", "Send message", "Submit", "Post", "Publish", "Delete account", "Delete", "Cancel my subscription", "Cancel booking",
            "Subscribe", "BOOK NOW", "Reserve a table", "Valider et payer", "Réserver", "Envoyer", "Supprimer", "Annuler la réservation", "Jetzt kaufen", "Zahlungspflichtig bestellen", "Löschen", "Pagar", "Enviar", "Prenota", "Invia", "Change password",
        ] {
            assert!(risky(&button(w)), "{w}");
        }
    }

    #[test]
    fn what_only_looks_is_not() {
        for w in [
            "Search", "Next", "Continue", "Add to basket", "Add to cart", "Cancel", "Close", "Accept all cookies", "Confirm my choices", "Submit review filter", "Show more", "Filter", "Apply filters", "Sort by price", "Annuler", "Rechercher", "Weiter", "Sign in", "Log in", "Find postcode",
            "Post code", "Bookings", "Booklist", "Payment methods", "Orders", "Sent", "Details", "", "Save draft", "Send later",
        ] {
            assert!(!risky(&button(w)), "{w}");
        }
    }

    #[test]
    fn a_link_is_reading_unless_it_takes_away_and_a_card_form_is_always_held() {
        let link = |w: &str| Target { link: true, ..button(w) };
        assert!(!risky(&link("Book a table")) && !risky(&link("Send us a message")));
        assert!(risky(&link("Delete this post")) && risky(&link("Unsubscribe")));
        assert!(risky(&Target { card: true, ..button("Continue") }), "whatever its button says");
        assert!(!risky(&Target { card: true, ..link("Terms") }));
        assert!(!risky(&Target { search: true, ..button("Submit") }));
        assert!(risky(&Target { search: true, ..button("Delete") }));
        let whole_card = "The Old Library Book now from £280 a day with parking and a kitchen";
        assert!(!risky(&button(whole_card)));
    }

    #[test]
    fn only_a_yes_about_the_step_covers_it() {
        assert!(asks_about_one("Book the 17:45 for 1 adult?", "Yes"));
        assert!(asks_about_one("Shall I go on?", "Send it"));
        assert!(!asks_about_one("Check the return ferry too?", "Yes"));
    }
}
