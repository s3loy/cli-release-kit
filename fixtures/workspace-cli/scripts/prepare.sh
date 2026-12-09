set -eu
root=target/release-assets
mkdir -p "$root/share/parcel" "$root/share/man/man1" \
  "$root/share/doc/parcel" "$root/completions"
printf '%s\n' '{"formats":["manifest","receipt"],"schema":1}' \
  > "$root/share/parcel/catalog.json"
printf '%s\n' \
  '.TH PARCEL 1' \
  '.SH NAME' \
  'parcel \- inspect release workspace resources' \
  '.SH SYNOPSIS' \
  'parcel --version | --channel | catalog' \
  > "$root/share/man/man1/parcel.1"
printf '%s\n' \
  '.TH PARCELCTL 1' \
  '.SH NAME' \
  'parcelctl \- inspect packaged release metadata' \
  '.SH SYNOPSIS' \
  'parcelctl --version | inspect' \
  > "$root/share/man/man1/parcelctl.1"
printf '%s\n' \
  'complete -W "--version --channel catalog --help" parcel' \
  > "$root/completions/parcel.bash"
