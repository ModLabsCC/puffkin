#!/usr/bin/env sh
# usage: gametests.sh <program>. Runs all GameTests and writes the report for Jenkins.
set -eu

packs=$PWD/assets/tests/worldgen-datapacks

# The server writes its files to this folder.
mkdir /tmp/gametests
cd /tmp/gametests
passed=yes
"$1" --tests --report --packs "$packs" > /tmp/gametests.log 2>&1 || passed=no
[ "$passed" = yes ] || cat /tmp/gametests.log
cp report.xml /out/gametests.xml
[ "$passed" = yes ]
