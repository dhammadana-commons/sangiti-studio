# Saṅgīti studio

Part of [Dhammadāna Commons](https://github.com/dhammadana-commons), which makes free courses for reading the Buddhist texts (Dhammadāna, the gift of the Dhamma). Content is always free; this repository holds only the studio's code.

The web app where scholars review and correct the courses Bahussuta teaches: accept, reject or correct exercises and lesson notes, and (editors) change lesson topics, order and curriculum status. Every decision is recorded under the scholar's name, with the previous version kept.

It is a static Rust/WebAssembly app (Leptos) that talks to Saṅgīti's Supabase directly: Supabase Auth for sign-in, PostgREST for reads and writes. Row-level security in the database decides what each account may do (see `db/migrations/0003_studio.sql` in the colophon repo); the app only shows or hides buttons to match. It works on phones too.

## Build and run

```sh
rustup target add wasm32-unknown-unknown
cargo install trunk --locked
trunk serve            # http://127.0.0.1:8080
trunk build --release --public-url ./   # static site in dist/
```

`config.js` holds the Supabase URL, the publishable key (public by design; never a secret key) and the sign-in buttons. It is copied as is, so providers can change without a rebuild.

## Deploy

Live at <https://dhammadana-commons.github.io/sangiti-studio/>. `.github/workflows/pages.yml` builds every pull request and deploys `main` to GitHub Pages.

## Sign-in setup (once, in the Supabase dashboard)

1. **Authentication › URL Configuration**: add the studio's address (for example `https://dhammadana-commons.github.io/sangiti-studio/`) to *Redirect URLs*, and `http://127.0.0.1:8080/` for local work.
2. **GitHub / Google**: Authentication › Sign In / Providers, enable the provider and paste the client id and secret from a GitHub OAuth app or Google OAuth client. Their callback URL is the one Supabase shows on that page.
3. **ORCID**:
   - At <https://orcid.org/developer-tools>, register a public API client. Its redirect URI is the callback URL Supabase shows in the next step.
   - In Supabase, Sign In / Providers › *New provider* › OpenID Connect with auto-discovery: identifier `custom:orcid`, issuer `https://orcid.org`, scope `openid`, the ORCID client id and secret. ORCID often doesn't share an email, so allow sign-in without a verified email.
   - The identifier must match the `id` in `config.js`.
4. **Email links** need nothing more (Supabase's built-in mailer is rate-limited; add SMTP for real use).

## Accounts

Anyone can sign in and request access; the account starts as `pending`. An admin approves it on the People page as `scholar` (reviews), `editor` (also edits lessons and curricula) or `admin` (also manages accounts). The first admin is set in the SQL editor:

```sql
update public.scholars set role = 'admin' where user_id = '<your auth user id>';
```
