#!/bin/sh
# Create fresh, loopback-only pilot settings. Never change an existing course.
set +x
set -eu
umask 077
dir=${1:?usage: init-managed-env.sh NEW_CONFIG_DIRECTORY}
network=course-$(openssl rand -hex 12)
secret=$(openssl rand -hex 32)
teacher=$(openssl rand -hex 32)
instance=$(python3 -c 'from uuid import uuid4; print(uuid4())')
mkdir -m 0700 -- "$dir"
printf 'instance_id = "%s"\n' "$instance" > "$dir/issuer-instance.toml"
printf '%s\n' "ET_NETWORK_NAME=$network" "ET_NETWORK_SECRET=$secret" \
    'COURSE_RELAY_LISTEN=tcp://127.0.0.1:18122' > "$dir/issuer.env"
printf '%s\n' 'COURSE_NAME=pilot' "COURSE_TEACHER_TOKEN=$teacher" "ET_NETWORK_NAME=$network" "COURSE_ISSUER_INSTANCE_ID=$instance" \
    'COURSE_CLASSROOM_URL=http://localhost:18119' 'COURSE_WEB_HOST=localhost:18119' \
    'COURSE_PEER=tcp://127.0.0.1:18122' > "$dir/classroom.env"
