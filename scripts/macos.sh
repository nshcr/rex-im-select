#!/usr/bin/env bash
# Sign a standalone universal CLI, then submit and wait in separate CI jobs.
set -euo pipefail
export LC_ALL=C COPYFILE_DISABLE=1
archive=rex-im-select-macos-universal.tar.gz
work=$(mktemp -d "${RUNNER_TEMP:?}/rex-sign.XXXXXXXX")
binary="$work/rex-im-select"
keychain="$work/signing.keychain-db"
cleanup() {
    if [[ -e $keychain ]]; then security delete-keychain "$keychain" || true; fi
    rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

verify() {
    local arch details
    codesign --verify --strict --all-architectures "$binary"
    for arch in arm64 x86_64; do
        details=$(codesign -dvvv --arch "$arch" "$binary" 2>&1)
        grep -q '^Authority=Developer ID Application:' <<< "$details"
        grep -Fxq "TeamIdentifier=${MACOS_TEAM_ID:?}" <<< "$details"
        grep -q '^Timestamp=' <<< "$details"
        grep -q 'flags=.*(runtime)' <<< "$details"
    done
}

if [[ $1 == sign ]]; then
    tar -xzf "target/dist/$archive" -C "$work" rex-im-select LICENSE NOTICES.txt
    umask 077
    printf '%s' "${MACOS_CERTIFICATE:?}" | base64 -D > "$work/identity.p12"
    password=$(openssl rand -hex 32)
    security create-keychain -p "$password" "$keychain"
    security unlock-keychain -p "$password" "$keychain"
    security import "$work/identity.p12" -k "$keychain" -f pkcs12 \
        -P "${MACOS_CERTIFICATE_PASSWORD:?}" -T /usr/bin/codesign
    security set-key-partition-list -S apple-tool:,apple: -s -k "$password" "$keychain" >/dev/null
    codesign --force --identifier com.github.nshcr.rex-im-select --timestamp --options runtime --keychain "$keychain" \
        --sign "${MACOS_SIGNING_IDENTITY:?}" "$binary"
    unset MACOS_CERTIFICATE MACOS_CERTIFICATE_PASSWORD
    verify
    mkdir -p target/signed
    tar -czf "target/signed/$archive" -C "$work" rex-im-select LICENSE NOTICES.txt
    exit 0
fi

umask 077
key="$work/AuthKey.p8"
if [[ ${APPLE_NOTARIZATION_PRIVATE_KEY:?} == *'BEGIN PRIVATE KEY'* ]]; then
    printf '%s\n' "$APPLE_NOTARIZATION_PRIVATE_KEY" > "$key"
else
    printf '%s' "$APPLE_NOTARIZATION_PRIVATE_KEY" | base64 -D > "$key"
fi
unset APPLE_NOTARIZATION_PRIVATE_KEY
auth=(--key "$key" --key-id "${APPLE_NOTARIZATION_KEY_ID:?}" --issuer "${APPLE_NOTARIZATION_ISSUER_ID:?}")

case $1 in
    submit)
        tar -xzf "target/signed/$archive" -C "$work" rex-im-select
        verify
        # Apple accepts a ZIP for submission. A standalone executable cannot be stapled.
        zip -qj "$work/submission.zip" "$binary"
        response=$(xcrun notarytool submit "$work/submission.zip" "${auth[@]}" --no-wait --output-format json)
        id=$(jq -er '.id | select(test("^[0-9a-fA-F]{8}(-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}$"))' <<< "$response")
        echo "submission=$id" >> "${GITHUB_OUTPUT:?}"
        ;;
    wait)
        id=${SUBMISSION_ID:?}
        if ! xcrun notarytool wait "$id" "${auth[@]}" --timeout 30m --output-format json > "$work/result.json" ||
           ! jq -e --arg id "$id" '.id == $id and .status == "Accepted"' "$work/result.json" >/dev/null; then
            echo "Notarization $id did not return Accepted" >&2
            xcrun notarytool log "$id" "${auth[@]}" | jq '.issues' >&2 || true
            exit 1
        fi
        ;;
    *) echo "usage: $0 sign|submit|wait" >&2; exit 2 ;;
esac
