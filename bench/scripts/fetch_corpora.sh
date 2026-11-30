#!/bin/sh
# Clone the judged corpora into bench/corpus/ at the exact commits the README numbers
# were measured on. They are not redistributed with xmloom.
set -e
cd "$(dirname "$0")/../corpus" 2>/dev/null || { mkdir -p "$(dirname "$0")/../corpus"; cd "$(dirname "$0")/../corpus"; }
fetch() { # dir url commit
  if [ ! -d "$1/.git" ]; then git init -q "$1" && git -C "$1" remote add origin "$2"; fi
  git -C "$1" fetch -q --depth 1 origin "$3" && git -C "$1" checkout -q FETCH_HEAD
  echo "$1 @ $3"
}
fetch qt3 https://github.com/w3c/qt3tests 201a6e466940cdfc727f4babfedcde5332b9f578
fetch xslt30 https://github.com/w3c/xslt30-test fddf1cf920087e791f13315d68dfbe874d97dc56
fetch en16931 https://github.com/ConnectingEurope/eInvoicing-EN16931 b17b2695e5e3e021945c38658326b78a76f80f84
fetch peppol https://github.com/OpenPEPPOL/peppol-bis-invoice-3 38d693d71d28d813781323a6ca97324edcc4d239
fetch xrechnung-schematron https://github.com/itplr-kosit/xrechnung-schematron 7e3ddbe224674427fd174a8406635708b0d50ed1
fetch xrechnung-testsuite https://github.com/itplr-kosit/xrechnung-testsuite 1ce1dafffd035e5ce59a7ab0d3bf44ac14af16c9
