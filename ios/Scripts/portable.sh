#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/../.."

for script in ios/{Scripts,BuildScripts,ci_scripts}/*.sh; do
    bash -n "$script"
done
clang -std=c11 -Wall -Werror -fsyntax-only -x c-header ios/Melody/Client.h
swiftc -frontend -parse ios/BuildScripts/Icon.swift
for target in arm64-apple-ios17.0 arm64-apple-ios17.0-simulator; do
    swiftc -frontend -parse -target "$target" -D DEBUG ios/Melody/*.swift ios/MelodyUITests/*.swift
    swiftc -frontend -parse -target "$target" ios/Melody/*.swift
done
echo 'Checked Swift syntax and C header without linking the Apple SDK'
