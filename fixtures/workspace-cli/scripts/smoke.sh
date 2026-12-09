set -eu
root=$KIT_ARCHIVE_DIR
test -x "$root/parcel"
test -x "$root/parcelctl"
test -f "$root/share/parcel/catalog.json"
test "$("$root/parcel" --channel)" = stable
test "$("$root/parcel" catalog)" = '{"formats":["manifest","receipt"],"schema":1}'
test "$("$root/parcelctl" inspect)" = 'catalog ok'
stdout=$root/error.stdout
stderr=$root/error.stderr
set +e
"$root/parcel" unknown >"$stdout" 2>"$stderr"
status=$?
set -e
test "$status" -eq 2
test ! -s "$stdout"
case "$(cat "$stderr")" in
  *'usage: parcel'*) ;;
  *) exit 1 ;;
esac
printf '%s\n' 'consumer check stdout'
printf '%s\n' 'consumer check stderr' >&2
