#!/usr/bin/env bash
# The client battery: each suite starts a new fakecard in the vpcd reader and runs one client against it.
# Prints `ok` or `FAIL` per check. A known limit (ROADMAP.md) prints `no`, and `CHANGED` once it starts to work.
# Exits 1 if there is any `FAIL` or `CHANGED`.
#
#   battery [suite...]      suites: opensc yubico ykcs11 ykman pivgo (default: all)
#   ATR=fake|usb|pivkey|<hex>   the Answer-to-Reset (default fake)
#   CARD=standard               leave out what Yubico's clients need (default: with it)
#   OUT=<dir>               where the card and pcscd logs go (default /tmp/out)
set -u

ATR=${ATR:-fake}
OUT=${OUT:-/tmp/out}
READER="Virtual PCD 00 00"
OSC=/usr/lib/x86_64-linux-gnu/opensc-pkcs11.so
YKCS=/usr/lib/x86_64-linux-gnu/libykcs11.so
# The public test values of the card.
PIN=123456
PUK=12345678
MGM=010203040506070801020304050607080102030405060708
FAILS=0
PASSES=0
LIMITS=0
CARD_PID=
CARD_FLAGS=()
[ "${CARD:-}" = standard ] && CARD_FLAGS=(--standard)

mkdir -p "$OUT"
work=$(mktemp -d)
cd "$work" || exit 2

check() {
    local name=$1 output
    shift
    if output=$("$@" 2>&1 </dev/null); then
        echo "ok   $name"
        PASSES=$((PASSES + 1))
    else
        echo "FAIL $name"
        printf '%s\n' "$output" | tail -n 5 | sed 's/^/       | /'
        FAILS=$((FAILS + 1))
    fi
}

# Something the client is known not to get from this card.
limit() {
    local name=$1
    shift
    if "$@" >/dev/null 2>&1 </dev/null; then
        echo "CHANGED $name: a known limit now works; update ROADMAP.md"
        FAILS=$((FAILS + 1))
    else
        echo "no   $name"
        LIMITS=$((LIMITS + 1))
    fi
}

# The client fails and says why.
refused() { # text command...
    local want=$1 output
    shift
    if output=$("$@" 2>&1 </dev/null); then
        printf '%s\n' "succeeded:" "$output"
        return 1
    fi
    printf '%s\n' "$output"
    grep -qF -- "$want" <<<"$output"
}

# What the card has logged from line $2 of suite $1 on.
since() { tail -n "+$2" "$OUT/card-$1.log"; }
log_end() { echo $(($(wc -l <"$OUT/card-$1.log") + 1)); }

start_card() {
    fakecard --atr "$ATR" "${CARD_FLAGS[@]}" >"$OUT/card-$1.log" 2>&1 &
    CARD_PID=$!
    for _ in $(seq 100); do
        opensc-tool -a >/dev/null 2>&1 && return 0
        sleep 0.2
    done
    echo "the card did not appear in the reader" >&2
    cat "$OUT/card-$1.log" "$OUT/pcscd.log" >&2
    exit 2
}

stop_card() {
    kill "$CARD_PID"
    wait "$CARD_PID" 2>/dev/null
    for _ in $(seq 100); do
        opensc-tool -a >/dev/null 2>&1 || return 0
        sleep 0.2
    done
}

# A certificate for a public key the card made, issued by a throwaway CA.
issue() {
    [ -f ca.pem ] || openssl req -x509 -newkey rsa:2048 -nodes -subj "/CN=fakecard test CA" -keyout ca.key -out ca.pem 2>/dev/null
    openssl x509 -new -subj "/CN=fakecard $1" -force_pubkey "$2" -CA ca.pem -CAkey ca.key -days 2 -out "$3"
}

verifies() { openssl dgst "-$1" -verify "$2" -signature "$3" msg; }
self_signed() { openssl verify -check_ss_sig -CAfile "$1" "$1"; }

# --- OpenSC -----------------------------------------------------------------------------------------------------

osc() { pkcs11-tool --module "$OSC" "$@"; }

# piv-tool 0.26.1 exits 1 after it has succeeded, so each check looks at what it left behind.
osc_generate() { # slot algorithm pubkey
    rm -f "$3"
    piv-tool -A M:9B:03 -G "$1:$2" -o "$3"
    openssl pkey -pubin -in "$3" -noout
}

osc_load() { # slot id certificate
    piv-tool -A M:9B:03 -C "$1" -i "$3"
    openssl x509 -in "$3" -outform DER -out want.der &&
        osc --read-object --type cert --id "$2" -o got.der && cmp want.der got.der
}

osc_sign_rsa() {
    osc --login --pin "$PIN" --sign --mechanism SHA256-RSA-PKCS --id 01 -i msg -o rsa.sig && verifies sha256 9a.pub rsa.sig
}

osc_sign_ec() { # id hash pubkey
    openssl dgst "-$2" -binary msg >digest &&
        osc --login --pin "$PIN" --sign --mechanism ECDSA --signature-format openssl --id "$1" -i digest -o ec.sig &&
        verifies "$2" "$3" ec.sig
}

osc_decrypt() {
    openssl pkeyutl -encrypt -pubin -inkey 9a.pub -in msg -out cipher &&
        osc --login --pin "$PIN" --decrypt --mechanism RSA-PKCS --id 01 -i cipher -o plain &&
        cmp msg plain
}

osc_derive() {
    openssl ecparam -name prime256v1 -genkey -noout -out peer.key &&
        openssl pkey -in peer.key -pubout -outform DER -out peer.der &&
        osc --login --pin "$PIN" --derive --mechanism ECDH1-DERIVE --id 03 -i peer.der -o card.z &&
        openssl pkeyutl -derive -inkey peer.key -peerkey 9d.pub -out host.z &&
        cmp card.z host.z
}

# The PIN is wrong three times, which blocks it.
osc_block() {
    for _ in 1 2 3; do osc --login --pin 000000 --list-objects >/dev/null 2>&1; done
}

# The cause of the limit: CHANGE REFERENCE DATA (INS 24) of the PIN, with the PUK 12345678 as the old value, and no
# RESET RETRY COUNTER (INS 2C).
osc_unlock_sent_change() { # mark
    since opensc "$1" | grep '^> 00240080103132333435363738' && ! since opensc "$1" | grep '^> 002C'
}

suite_opensc() {
    export PIV_EXT_AUTH_KEY="$work/mgm"
    echo "$MGM" | sed 's/../&:/g; s/:$//' >mgm
    check "opensc-tool reads the ATR" opensc-tool -a
    check "opensc-tool names a PIV card" sh -c 'opensc-tool -n | grep "Identity Verification"'
    check "piv-tool generates RSA 2048 in 9A" osc_generate 9A 07 9a.pub
    check "piv-tool generates P-384 in 9C" osc_generate 9C 14 9c.pub
    check "piv-tool generates P-256 in 9D" osc_generate 9D 11 9d.pub
    check "piv-tool generates P-256 in 9E" osc_generate 9E 11 9e.pub
    local -A ids=([9a]=01 [9c]=02 [9d]=03 [9e]=04)
    for slot in 9a 9c 9d 9e; do
        check "openssl issues a certificate for $slot" issue "$slot" "$slot.pub" "$slot.pem"
        check "piv-tool loads the certificate of $slot" osc_load "${slot^^}" "${ids[$slot]}" "$slot.pem"
    done
    check "pkcs15-tool lists the certificates" sh -c 'test "$(pkcs15-tool --list-certificates | grep -c "X.509 Certificate")" -eq 4'
    check "pkcs11-tool lists objects" osc --list-objects
    check "pkcs11-tool signs with RSA 9A" osc_sign_rsa
    check "pkcs11-tool signs with P-384 9C" osc_sign_ec 02 sha384 9c.pub
    check "pkcs11-tool signs with P-256 9E" osc_sign_ec 04 sha256 9e.pub
    check "pkcs11-tool decrypts with RSA 9A" osc_decrypt
    check "pkcs11-tool derives with ECDH 9D" osc_derive
    check "piv-tool generates RSA 3072 in 9A" osc_generate 9A 05 9a.pub
    check "openssl issues a certificate for the RSA 3072 key" issue 9a 9a.pub 9a.pem
    check "piv-tool loads the RSA 3072 certificate" osc_load 9A 01 9a.pem
    check "pkcs11-tool signs with RSA 3072 9A" osc_sign_rsa
    check "pkcs11-tool changes the PIN" osc --login --pin "$PIN" --change-pin --new-pin 654321
    check "pkcs11-tool reports a wrong PIN" refused CKR_PIN_INCORRECT osc --login --pin 000000 --list-objects
    osc_block
    check "pkcs11-tool reports a blocked PIN" refused CKR_PIN_LOCKED osc --login --pin 654321 --list-objects
    local mark
    mark=$(log_end opensc)
    limit "pkcs11-tool unlocks the PIN with the PUK" osc --unlock-pin --puk "$PUK" --new-pin 112233
    check "pkcs11-tool --unlock-pin sends CHANGE REFERENCE DATA with the PUK" osc_unlock_sent_change "$mark"
    check "pkcs15-tool unblocks and resets the PIN with the PUK" pkcs15-tool --unblock-pin --puk "$PUK" --new-pin "$PIN"
    check "pkcs11-tool signs with the reset PIN" osc_sign_rsa
}

# --- yubico-piv-tool -----------------------------------------------------------------------------------------------

ypt() { yubico-piv-tool -r "$READER" "$@"; }

ypt_selfsign() { # slot
    ypt -a verify-pin -P "$PIN" -a selfsign-certificate -s "$1" -S "/CN=fakecard $1/" -i "$1.pub" -o "$1.pem" && self_signed "$1.pem"
}

ypt_generate() { check "generates $2 in $1" ypt -s "$1" -A "$2" -a generate -o "$1.pub"; }

ypt_import() { check "imports the $2 certificate of $1" ypt -a import-certificate -s "$1" -i "$1.pem"; }

ypt_provision() { # slot algorithm: a key that may sign, so it signs its own certificate
    ypt_generate "$1" "$2"
    check "self-signs a $2 certificate in $1" ypt_selfsign "$1"
    ypt_import "$1" "$2"
}

ypt_decipher() { # algorithm: a key management key does not sign, so a CA issues the certificate of 9D
    ypt_generate 9d "$1"
    check "openssl issues a $1 certificate for 9d" issue 9d 9d.pub 9d.pem
    ypt_import 9d "$1"
    check "test-decipher with 9D ($1)" ypt -a verify-pin -P "$PIN" -a test-decipher -s 9d -i 9d.pem
}

suite_yubico() {
    check "yubico-piv-tool status" ypt -a status
    check "yubico-piv-tool version" ypt -a version
    ypt_provision 9a RSA2048
    ypt_provision 9c ECCP384
    ypt_provision 9e ECCP256
    check "test-signature with 9A" ypt -a verify-pin -P "$PIN" -a test-signature -s 9a -i 9a.pem
    check "test-signature with 9C" ypt -a verify-pin -P "$PIN" -a test-signature -s 9c -i 9c.pem
    ypt_decipher ECCP256
    limit "self-signs with the key management key 9D" ypt_selfsign 9d
    ypt_decipher RSA2048
    limit "generates RSA 3072 in 9D" ypt -s 9d -A RSA3072 -a generate -o big.pub
    limit "generates in the retired slot 82" ypt -s 82 -A ECCP256 -a generate -o 82.pub
    check "reads the certificate of 9A back" sh -c "yubico-piv-tool -r '$READER' -a read-certificate -s 9a -o back.pem && cmp back.pem 9a.pem"
    check "set-chuid" ypt -a set-chuid
    check "set-ccc" ypt -a set-ccc
    check "change-pin" ypt -a change-pin -P "$PIN" -N 654321
    check "change-puk" ypt -a change-puk -P "$PUK" -N 87654321
    check "reports a wrong PIN" refused "tries left before pin is blocked" ypt -a verify-pin -P 000000
    for _ in 1 2; do ypt -a verify-pin -P 000000 >/dev/null 2>&1; done
    check "reports a blocked PIN" refused "Pin code blocked" ypt -a verify-pin -P 654321
    check "unblock-pin" ypt -a unblock-pin -P 87654321 -N "$PIN"
    check "verifies the PIN after unblock-pin" ypt -a verify-pin -P "$PIN"
    limit "set-mgm-key" ypt -a set-mgm-key -n "$MGM"
    limit "import-key" sh -c "openssl ecparam -name prime256v1 -genkey -noout -out k.pem && yubico-piv-tool -r '$READER' -a import-key -s 83 -i k.pem"
    limit "attest 9A" ypt -a attest -s 9a
    check "delete-certificate" ypt -a delete-certificate -s 9c
}

# --- ykcs11 --------------------------------------------------------------------------------------------------------

ykc() { pkcs11-tool --module "$YKCS" "$@"; }

ykc_sign_rsa() {
    ykc --login --pin "$PIN" --sign --mechanism SHA256-RSA-PKCS --id 01 -i msg -o rsa.sig && verifies sha256 9a.pub rsa.sig
}

ykc_sign_ec() {
    openssl dgst -sha256 -binary msg >digest &&
        ykc --login --pin "$PIN" --sign --mechanism ECDSA --signature-format openssl --id 04 -i digest -o ec.sig &&
        verifies sha256 9e.pub ec.sig
}

ykc_so() { ykc --login --login-type so --so-pin "$MGM" "$@"; }

ykc_decrypt() {
    openssl pkeyutl -encrypt -pubin -inkey 9a.pub -in msg -out cipher &&
        ykc --login --pin "$PIN" --decrypt --mechanism RSA-PKCS --id 01 -i cipher -o plain &&
        cmp msg plain
}

ykc_derive() {
    openssl ecparam -name prime256v1 -genkey -noout -out peer.key &&
        openssl pkey -in peer.key -pubout -outform DER -out peer.der &&
        ykc --login --pin "$PIN" --derive --mechanism ECDH1-DERIVE --id 03 -i peer.der -o card.z &&
        openssl pkeyutl -derive -inkey peer.key -peerkey 9d.pub -out host.z &&
        cmp card.z host.z
}

# Another client asks the card: the new PIN is taken and the old one is not.
ykc_change_pin() {
    ykc --login --pin "$PIN" --change-pin --new-pin 654321 &&
        ypt -a verify-pin -P 654321 &&
        refused "tries left" ypt -a verify-pin -P "$PIN"
}

# libykcs11 takes C_SetPIN as RESET RETRY COUNTER when the old value starts `puk:` and the new one `pin:`.
ykc_unblock() {
    ykc --unlock-pin --puk "puk:$PUK" --new-pin "pin:$PIN" && ypt -a verify-pin -P "$PIN" && ykc_sign_rsa
}

# A new certificate for the key of 9E, written through ykcs11, read by yubico-piv-tool and checked by openssl.
ykc_write_certificate() {
    issue "9e written" 9e.pub written.pem &&
        openssl x509 -in written.pem -outform DER -out written.der &&
        ykc_so --write-object written.der --type cert --id 04 &&
        ypt -a read-certificate -s 9e -o back.pem &&
        openssl x509 -in back.pem -outform DER -out back.der &&
        cmp written.der back.der &&
        openssl verify -CAfile ca.pem back.pem
}

ykc_delete_certificate() {
    ykc_so --delete-object --type cert --id 04 &&
        refused "object not found" ykc --read-object --type cert --id 04 -o gone.der &&
        ! ypt -a read-certificate -s 9e -o gone.pem
}

# The causes of the two limits: the management key is taken and then nothing is written to the card for a data object,
# and Yubico's IMPORT (INS FE) is answered 6D00 for a private key.
ykc_sent_no_put() { since ykcs11 "$1" | grep '^> 0087039B' && ! since ykcs11 "$1" | grep -E '^> (00|10)DB'; }
ykc_sent_import() { since ykcs11 "$1" | grep -A1 '^> 00FE' | grep '^< 6D00'; }

suite_ykcs11() {
    ypt_provision 9a RSA2048
    ypt_provision 9e ECCP256
    check "ykcs11 sees a token" sh -c "pkcs11-tool --module $YKCS --list-slots | grep 'token label'"
    check "ykcs11 lists the certificate of 9A" sh -c "pkcs11-tool --module $YKCS --list-objects | grep 'Certificate Object'"
    check "ykcs11 signs with RSA 9A" ykc_sign_rsa
    check "ykcs11 signs with P-256 9E" ykc_sign_ec
    check "ykcs11 generates P-256 in 9C" ykc_so --keypairgen --key-type EC:prime256v1 --id 02
    check "ykcs11 decrypts with RSA 9A" ykc_decrypt
    ypt_generate 9d ECCP256
    check "openssl issues a certificate for 9d" issue 9d 9d.pub 9d.pem
    ypt_import 9d ECCP256
    check "ykcs11 derives with ECDH 9D" ykc_derive
    check "ykcs11 writes a certificate" ykc_write_certificate
    check "ykcs11 deletes a certificate" ykc_delete_certificate
    head -c 64 /dev/urandom >blob
    openssl ecparam -name prime256v1 -genkey -noout |
        openssl pkcs8 -topk8 -nocrypt -outform DER -out import.der
    local mark
    mark=$(log_end ykcs11)
    limit "ykcs11 writes a data object" ykc_so --write-object blob --type data --application-id 2.16.840.1.101.3.7.2.96.80
    check "ykcs11 sends no PUT DATA for a data object" ykc_sent_no_put "$mark"
    mark=$(log_end ykcs11)
    limit "ykcs11 imports a private key" ykc_so --write-object import.der --type privkey --id 03
    check "ykcs11 sends IMPORT, which the card does not have" ykc_sent_import "$mark"
    check "ykcs11 changes the PIN" ykc_change_pin
    check "ykcs11 reports a wrong PIN" refused CKR_PIN_INCORRECT ykc --login --pin 000000 --list-objects
    for _ in 1 2; do ykc --login --pin 000000 --list-objects >/dev/null 2>&1; done
    check "ykcs11 reports a blocked PIN" refused CKR_PIN_LOCKED ykc --login --pin 654321 --list-objects
    check "ykcs11 unblocks the PIN with the PUK" ykc_unblock
}

# --- yubikey-manager -----------------------------------------------------------------------------------------------

ykm() { /opt/ykman/bin/ykman -r "$READER" piv "$@"; }

ykm_certificate() { # slot
    ykm certificates generate -m "$MGM" -P "$PIN" -s "CN=fakecard $1" "$1" "$1.pub" &&
        ykm certificates export "$1" "$1.pem" && self_signed "$1.pem"
}

ykm_import() {
    issue 9c 9c.pub imported.pem && ykm certificates import -m "$MGM" -P "$PIN" 9c imported.pem
}

suite_ykman() {
    check "ykman piv info" ykm info
    check "generates P-256 in 9A" ykm keys generate -m "$MGM" -P "$PIN" -a ECCP256 9a 9a.pub
    check "generates a certificate in 9A" ykm_certificate 9a
    check "generates RSA 2048 in 9D" ykm keys generate -m "$MGM" -P "$PIN" -a RSA2048 9d 9d.pub
    check "generates a certificate in 9D" ykm_certificate 9d
    check "generates P-384 in 9C" ykm keys generate -m "$MGM" -P "$PIN" -a ECCP384 9c 9c.pub
    check "imports a certificate into 9C" ykm_import
    check "generates a CHUID" ykm objects generate -m "$MGM" -P "$PIN" chuid
    check "change-pin" ykm access change-pin -P "$PIN" -n 654321
    check "change-puk" ykm access change-puk -p "$PUK" -n 87654321
    check "unblock-pin" ykm access unblock-pin -p 87654321 -n "$PIN"
    limit "change-management-key" ykm access change-management-key -m "$MGM" -n "$MGM" -a TDES -f
}

# --- piv-go --------------------------------------------------------------------------------------------------------

suite_pivgo() {
    local line
    while IFS= read -r line; do
        case $line in
        "ok "*) PASSES=$((PASSES + 1)) ;;
        "FAIL "* | "CHANGED "*) FAILS=$((FAILS + 1)) ;;
        "no "*) LIMITS=$((LIMITS + 1)) ;;
        esac
        printf '%s\n' "$line"
    done < <(pivgo "$READER" 2>&1)
}

# -------------------------------------------------------------------------------------------------------------------

pcscd --foreground --disable-polkit >"$OUT/pcscd.log" 2>&1 &
PCSCD=$!
trap 'kill $PCSCD 2>/dev/null' EXIT
sleep 1
printf 'fakecard client battery\n' >msg

suites=("$@")
[ ${#suites[@]} -gt 0 ] || suites=(opensc yubico ykcs11 ykman pivgo)
echo "ATR: $ATR, card: ${CARD:-default}"
for suite in "${suites[@]}"; do
    echo "== $suite"
    rm -f ./*.pub ./*.pem ./*.key
    start_card "$suite"
    "suite_$suite"
    stop_card
done
echo "== $PASSES ok, $LIMITS known limits, $FAILS failed"
[ "$FAILS" -eq 0 ]
