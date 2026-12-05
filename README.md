<p align="center"><img src="brand/dhammadana-logo.svg" width="160" alt="Dhammadāna logo: the Dhamma wheel over an open book in an open hand"></p>

# Saṅgīti studio

[![License: CC BY-NC-SA 4.0](https://img.shields.io/badge/License-CC%20BY--NC--SA%204.0-lightgrey.svg)](https://creativecommons.org/licenses/by-nc-sa/4.0/)

Part of [Dhammadāna Commons](https://github.com/dhammadana-commons), which makes free courses for reading the Buddhist texts (Dhammadāna, the gift of the Dhamma). Content is always free; this repository holds only the studio's code.

The web app where scholars review and correct the courses Bahussuta teaches: accept, reject or correct exercises and lesson notes, and (editors) change lesson topics, order and curriculum status. Every decision is recorded under the scholar's name, with the previous version kept.

It is a static Rust/WebAssembly app (Leptos) that talks to Saṅgīti's Supabase directly: Supabase Auth for sign-in, PostgREST for reads and writes. Row-level security in the database decides what each account may do (see `db/migrations/0003_studio.sql` in the sangiti repo); the app only shows or hides buttons to match. It works on phones too.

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

## Brand

Colours, logo and favicon come from the Dhammadāna brand kit in Saṅgīti ([docs/brand.md](https://github.com/dhammadana-commons/sangiti/blob/main/docs/brand.md)). `style.css` copies its theme values and `brand/` holds the logo files it uses.

## Licence

[![License: CC BY-NC-SA 4.0](https://img.shields.io/badge/License-CC%20BY--NC--SA%204.0-lightgrey.svg)](https://creativecommons.org/licenses/by-nc-sa/4.0/)

Copyright © 2026 Dhammadāna Commons contributors. Code and content are licensed under [Creative Commons Attribution-NonCommercial-ShareAlike 4.0 International](LICENSE) (CC BY-NC-SA 4.0), unless `REUSE.toml` declares otherwise for a path. That means anyone may use, share and adapt this work for non-commercial purposes, with attribution, under the same licence. CC BY-NC-SA is not an OSI open-source licence; that is deliberate.

**Dhammadāna.** These tools and courses are a gift of the Dhamma, and the Dhamma is not for sale. Please do not clone them into a paid product: the licence forbids it, and so does the spirit in which they are given.

**Attribution.** Credit "Dhammadāna Commons contributors" with a link to this repository, plus the upstream sources listed in [SOURCES.md](https://github.com/dhammadana-commons/sangiti/blob/main/SOURCES.md) where you reuse course content.

Contributions are welcome under the same licence, with a DCO sign-off: see [CONTRIBUTING.md](CONTRIBUTING.md).
