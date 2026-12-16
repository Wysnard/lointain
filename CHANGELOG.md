# Changelog

## Unreleased

- Each Space has its own logins: its own cookies, site storage, saved passwords, autofill and site permissions (see README, "Each Space has its own logins"). Upgrading keeps you signed in in every Space.
- `lointain spaces delete <name|id>` now asks for `--yes`, as deleting a Space also deletes its logins. Without it, the command says what would go and prints the command to run. `lointain spaces reset <name|id> --yes` signs a Space out of every site.
- `lointain spaces jars` lists each Space's cookie jar, and any jar kept on disk that no Space uses now (a Space of that name takes it back).
- Sleeping tabs: a tab holding a form field with text in it no longer sleeps, so that text is not lost.
