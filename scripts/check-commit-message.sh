#!/usr/bin/env bash
# Is this a conventional commit subject? `type(scope)!: description`, scope and ! optional
# (https://www.conventionalcommits.org). release-please reads them on `main` to pick the next
# version and write CHANGELOG.md, and silently leaves out any subject it cannot read.
#
#   scripts/check-commit-message.sh --file FILE       a commit message (scripts/hooks/commit-msg)
#   scripts/check-commit-message.sh --title "TITLE"   a pull request title (.github/workflows/pr-title.yml)
#
# --file lets through what never reaches `main` as a subject: merge commits, and the fixup!,
# squash! and amend! commits a rebase folds away.
set -euo pipefail

releasing='feat|fix|perf|revert'
quiet='refactor|docs|test|build|ci|chore|style'

case "${1:-}" in
  --title) subject=${2-} ;;
  --file)
    subject=$(awk 'NF && !/^#/ { print; exit }' "${2:?--file needs a path}")
    if [[ $subject =~ ^(Merge\ |(fixup|squash|amend)!\ ) ]]; then exit 0; fi
    ;;
  *) echo "usage: $0 --file FILE | --title TITLE" >&2; exit 2 ;;
esac

pattern="^($releasing|$quiet)(\([^()[:space:]]+\))?!?: [^[:space:]]"
if [[ $subject =~ $pattern ]]; then exit 0; fi

cat >&2 <<MSG
Not a conventional commit subject: "$subject"

  type(scope): description     the scope is optional; a ! before the colon marks a breaking change,
                              which makes the next version a major one (1.0.0)

  In the changelog, and make a release:  ${releasing//|/, }
  Neither, unless breaking:              ${quiet//|/, }

  For example:  feat(bar): number the rows in view
                fix: keep the crash screen until another page arrives
                revert: number the rows in view
MSG
exit 1
