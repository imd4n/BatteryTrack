#!/usr/bin/env bash
set -euo pipefail

certificates=$(mktemp -d)
trap 'rm -rf "$certificates"' EXIT

for ca in root sub; do
    curl --proto '=https' --fail --silent --show-error --location --retry 2 --max-time 30 \
        "https://gu-st.ru/content/lending/russian_trusted_${ca}_ca_pem.crt" \
        --output "$certificates/$ca.crt"
done

# Pin the published root before accepting issuing certificates from the CA's
# certificate distribution endpoint.
fingerprint=$(openssl x509 -in "$certificates/root.crt" -noout -sha256 -fingerprint)
test "${fingerprint#*=}" = 'D2:6D:2D:02:31:B7:C3:9F:92:CC:73:85:12:BA:54:10:35:19:E4:40:5D:68:B5:BD:70:3E:97:88:CA:8E:CF:31'

curl --fail --silent --show-error --location --retry 2 --max-time 30 --max-filesize 65536 \
    http://nuc-cdp.digital.gov.ru/cdp/subca_ssl_rsa2024.crt \
    --output "$certificates/sub-2024.der"
openssl x509 -inform DER -in "$certificates/sub-2024.der" -out "$certificates/sub-2024.crt"
openssl verify -no-CApath -no-CAstore -CAfile "$certificates/root.crt" \
    "$certificates/sub.crt" "$certificates/sub-2024.crt"

registry_config=/etc/docker/certs.d/registry.red-soft.ru
sudo install -d "$registry_config"
cat "$certificates/root.crt" "$certificates/sub.crt" "$certificates/sub-2024.crt" |
    sudo tee "$registry_config/ca.crt" >/dev/null
sudo systemctl restart docker
