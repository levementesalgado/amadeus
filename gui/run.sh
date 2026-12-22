#!/usr/bin/env bash
# Compila e abre a interface Swing do AMADEUS.
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p out
javac -encoding UTF-8 -d out $(find src -name '*.java')
exec java -cp out amadeus.gui.AmadeusGui
