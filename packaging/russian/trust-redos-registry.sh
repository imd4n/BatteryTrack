#!/usr/bin/env bash
set -euo pipefail

certificates=$(mktemp -d)
trap 'rm -rf "$certificates"' EXIT

for ca in root sub; do
    curl --proto '=https' --fail --silent --show-error --location --retry 2 --max-time 30 \
        "https://gu-st.ru/content/lending/russian_trusted_${ca}_ca_pem.crt" \
        --output "$certificates/$ca.crt"
done

# Pin the published root before accepting issuing certificates.
fingerprint=$(openssl x509 -in "$certificates/root.crt" -noout -sha256 -fingerprint)
test "${fingerprint#*=}" = 'D2:6D:2D:02:31:B7:C3:9F:92:CC:73:85:12:BA:54:10:35:19:E4:40:5D:68:B5:BD:70:3E:97:88:CA:8E:CF:31'

curl --proto '=https' --fail --silent --show-error --location --retry 2 --max-time 30 \
    https://gu-st.ru/content/lending/windows_russian_trusted_root_ca.zip \
    --output "$certificates/bundle.zip"
unzip -p -C "$certificates/bundle.zip" '*russian*trusted*sub*ca*2024*.cer' \
    > "$certificates/sub-2024.cer"
openssl x509 -in "$certificates/sub-2024.cer" -out "$certificates/sub-2024.crt"
fingerprint=$(openssl x509 -in "$certificates/sub-2024.crt" -noout -sha256 -fingerprint)
test "${fingerprint#*=}" = '21:55:78:50:36:C9:00:DB:B5:F1:BB:2A:15:69:C8:0C:55:59:5B:D6:BF:94:86:7A:29:BB:DD:BC:7D:88:A3:F2'
openssl verify -no-CApath -no-CAstore -CAfile "$certificates/root.crt" \
    "$certificates/sub.crt" "$certificates/sub-2024.crt"

# This is a disposable GitHub-hosted runner. The daemon also uses the system store.
for ca in root sub sub-2024; do
    sudo install -m 644 "$certificates/$ca.crt" \
        "/usr/local/share/ca-certificates/redos-registry-$ca.crt"
done
sudo update-ca-certificates

registry_config=/etc/docker/certs.d/registry.red-soft.ru
sudo install -d "$registry_config"
cat "$certificates/root.crt" "$certificates/sub.crt" "$certificates/sub-2024.crt" |
    sudo tee "$registry_config/ca.crt" >/dev/null
sudo systemctl restart docker
