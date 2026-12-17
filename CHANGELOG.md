# Changelog

## Unreleased

- Each Space has its own logins: its own cookies, site storage, saved passwords, autofill and site permissions (see README, "Each Space has its own logins"). Upgrading keeps you signed in in every Space.
- `lointain spaces delete <name|id>` and `lointain spaces reset <name|id>` both need `--yes`, as each deletes logins (reset signs a Space out of every site). Without it, the command says what would go and prints the exact command to run.
- `lointain spaces jars` lists each Space's cookie jar, and any jar kept on disk that no Space uses now; `lointain spaces jars forget <jar> --yes` forgets one (also in Settings → General → Logins per Space, and the bar's "Forget unused logins…").
- Sleeping tabs: a tab holding a form field with text in it no longer sleeps, so that text is not lost.
