#!/bin/bash
exec "$(dirname "${BASH_SOURCE[0]}")/target/release/bench-blood" "$@"
