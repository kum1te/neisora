#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
jdk=${JAVA_HOME:-$(dirname "$(dirname "$(readlink -f "$(command -v javac)")")")}
cc -shared -pthread -std=c11 -Wall -Wextra -Werror -fPIC \
    -I"$jdk/include" -I"$jdk/include/linux" android/bridge.c tests/echo.c -o "$work/libneisora.so"
javac -encoding UTF-8 -d "$work" android/NativePlayer.java tests/BridgeTest.java
timeout 20 java -Xcheck:jni -Djava.library.path="$work" -cp "$work" BridgeTest "$work"
