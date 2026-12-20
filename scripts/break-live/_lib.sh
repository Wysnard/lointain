# Shared helpers for scenario files (sourced by scripts/break-live.sh before each scenario).
# seq_steps START GAP step... -> "START:step1,START+GAP:step2,..."
seq_steps() { local t=$1 g=$2; shift 2; local out="" s; for s in "$@"; do out="$out${out:+,}$(printf '%.2f' "$t"):$s"; t=$(echo "$t + $g" | bc -l); done; printf '%s' "$out"; }
# rep N STEP -> STEP repeated N times (for seq_steps)
rep() { local i; for ((i = 0; i < $1; i++)); do printf '%s\n' "$2"; done; }
b64() { printf '%s' "$1" | base64 | tr -d '\n'; }
