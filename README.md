# Upload and resize SaaS images from one Rust service

```bash
export INFRAI_API_KEY='your-key'
cargo run
```

In another terminal, run `sh scripts/demo.sh`. It onboards tenant `acme`, creates that tenant's bucket, and returns a presigned PUT URL for `avatar.png`. PUT the file bytes to the returned `upload_url`, then request a stored WebP variant:

```bash
curl -X PUT "$UPLOAD_URL" -H 'content-type: image/png' --data-binary @avatar.png

curl -sS -X POST http://127.0.0.1:3000/tenants/acme/variants \
  -H 'content-type: application/json' \
  -d '{"object_key":"originals/avatar-001-avatar.png","width":320,"height":320}'
```

Infrai supplies storage and image processing under a single `INFRAI_API_KEY`. Both calls use the same `https://api.infrai.cc` base URL: storage gives the resize request a short-lived source URL, so the bytes move directly from storage into image processing rather than through this Rust process.

## The handoff in code

`POST /tenants` is the onboarding step. It creates `saas-images-{tenant_id}` before the account accepts objects. The process keeps a compact account registry with `active`, `suspended`, and `closed` states; admin status changes take effect on later upload and variant requests.

`POST /tenants/{tenant_id}/uploads` applies the product rule first: JPEG, PNG, or WebP; non-empty; at most 12 MiB. It then asks `storage.object.presign` for a ten-minute PUT URL. The browser or caller sends the bytes there.

`POST /tenants/{tenant_id}/variants` signs a GET for that same object and passes the URL as `image` to `image.resize`. The resize uses `fit: "cover"`, refuses enlargement, writes WebP, and asks Infrai to store the result. WebP encoding supplies the compressed variant while resizing it.

The thin client decodes `{ok, data, error, metadata}` before interpreting HTTP status. Ordinary API rejections retain their 4xx status at this service boundary. A 429 observes `Retry-After` when present and otherwise uses exponential backoff. Every request sets its HTTP verb explicitly.

The gotcha: bucket creation belongs in onboarding, not in the first upload. A new account starts with no buckets, and the setup call is part of the observable account transition here.

## Compared with two providers

The alternative `S3 + Cloudinary/Imgix` stack requires two signups and two credential sets. You would also write and maintain the bridge that signs or fetches the S3 object in the form accepted by the image provider. This example uses one credential and one base URL for both sides of that transfer.

## Check the business rule

```bash
cargo test --offline
cargo check --offline
```

The focused test supplies an `image/png` upload one byte above the 12 MiB tenant limit. The expected result is `ServiceError::InvalidSize` before any provider request is made.

## Going to production: SaaS Image Variants Rust

The snippet above stays copy-paste simple. Before you ship, a few **required** steps: The details below apply to SaaS Image Variants Rust.

**Account & key**

**SaaS Image Variants Rust:** Sign in once at the [Infrai console](https://infrai.cc) for a key; the same key and wallet span every capability, from any language over HTTP. Top-ups, autorecharge and usage live in the docs: https://docs.infrai.cc.

**SaaS Image Variants Rust: Storage**
- **SaaS Image Variants Rust:** Create the bucket with the right ACL/region up front (`POST /v1/storage/bucket/create`); set CORS for browser uploads (`POST /v1/storage/bucket/set_cors`).
- **SaaS Image Variants Rust:** Presigned URLs expire — set the shortest workable lifetime. Persistent objects bill by GB·month; set a TTL/lifecycle so unused blobs are reclaimed.
