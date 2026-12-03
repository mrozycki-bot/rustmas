#!/bin/bash
set -e

mkdir -p ../target/animations

for d in */; do
    cd "$d"
    crabwrap
    mv *.crab ../../target/animations/
    cd ..
done
