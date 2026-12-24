#!/bin/bash
# Compiles java/ to library.jar and the tests' classes to tests/classes.jar. Needed after a change
# in java/, tests/ or the plugin interface, with Java 25 and a folder that has Paper's API and
# everything it needs, as plugins/openbukkit/libraries of a server that ran a Bukkit plugin does.
#
#   JAVA_HOME=<jdk> tools/build.sh <folder with Paper's API>
set -euo pipefail
shopt -s inherit_errexit
libraries=$(cd "$1" && pwd)
cd "$(dirname "$0")/.."
unset JDK_JAVA_OPTIONS JAVA_TOOL_OPTIONS
java="$JAVA_HOME/bin"
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
native() { if command -v cygpath >/dev/null; then cygpath -m "$1"; else echo "$1"; fi; }
separator=:
if command -v cygpath >/dev/null; then separator=';'; fi
work=$(native "$out")
folder=$(native "$libraries")
class_path=$(find "$libraries" -name '*.jar' -printf "$folder/%P$separator")
paper=$(find "$libraries" -name 'paper-api-*.jar' -printf "$folder/%P" -quit)
date=2020-01-01T00:00:00Z

cargo run --quiet --example interface "$work/interface"
find java -name '*.java' >"$out/library.txt"
"$java/javac" -proc:none -nowarn --limit-modules java.base -d "$work/library" \
    --patch-module "java.base=java$separator$work/interface" "@$work/library.txt"
# The converter makes these itself, from the interface of its own version
rm -rf "$out/library/wit"
"$java/java" tools/Compare.java "$work/library" "$work/library/absent.txt" "$paper"
"$java/jar" --create --file library.jar --date "$date" --no-manifest -C "$work/library" .

"$java/javac" -nowarn -d "$work/jvm" tests/java/*.java tests/programs/*.java
for program in tests/programs/*.java; do
    name=$(basename "$program" .java)
    "$java/java" -cp "$work/jvm" "$name" >"tests/programs/$name.txt"
done
"$java/javac" -proc:none -nowarn -cp "$class_path" -d "$work/plugins" tests/bukkit/*.java
"$java/javac" -proc:none -nowarn --limit-modules java.base -d "$work/host" \
    --patch-module "java.base=tests/host$separator$work/library" \
    tests/host/Out.java tests/host/puffkin/Host.java
rm "$out"/jvm/Out*.class
"$java/jar" --create --file tests/classes.jar --date "$date" --no-manifest \
    -C "$work/jvm" . -C "$work/plugins" . -C "$work/host" .
