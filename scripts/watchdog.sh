#!/bin/bash
# Kills what `sour` started, once `sour` is gone. See src/feature/watchdog.rs.
#
# Standard input is a pipe that `sour` and, until they exec, its new children can write to. Each
# line adds or removes a process to kill. Its end means that `sour` has died, however it did.
#
#     + TOKEN group|tree PID
#     - TOKEN              forget it
#     ! TOKEN              kill it now

# It must outlive whatever stops `sour`.
trap '' HUP INT QUIT TERM
PATH=/bin:/usr/bin
targets=()

# The process and everything below it.
family() {
    local child
    for child in $(ps -A -o pid=,ppid= | awk -v parent="$1" '$2 == parent { print $1 }'); do
        family "$child"
    done
    echo "$1"
}

# Kills one entry of the list.
finish() {
    local scope id members
    read -r scope id <<<"$1"
    case $scope in
    group) kill -KILL -- "-$id" ;;
    tree)
        # Listed first: a process whose parent has died is no longer found below it.
        members=$(family "$id")
        # shellcheck disable=SC2086 # One argument per process.
        kill -KILL $members
        ;;
    esac
}

while read -r change token scope id; do
    case $change in
    +) targets[token]="$scope $id" ;;
    -) unset 'targets[token]' ;;
    !)
        [ -z "${targets[token]:-}" ] || finish "${targets[token]}"
        unset 'targets[token]'
        ;;
    esac
done

for target in "${targets[@]}"; do
    finish "$target"
done
