#!/bin/sh
set -eu

curl -sS -X POST http://127.0.0.1:3000/tenants \
  -H 'content-type: application/json' \
  -d '{"tenant_id":"acme"}'

curl -sS -X POST http://127.0.0.1:3000/tenants/acme/uploads \
  -H 'content-type: application/json' \
  -d '{"filename":"avatar.png","content_type":"image/png","bytes":204800,"request_id":"avatar-001"}'

