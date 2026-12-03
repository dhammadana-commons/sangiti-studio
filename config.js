// Colophon connection for the studio. The publishable key is public by design: Colophon's
// row-level security decides what each signed-in scholar may read and change. Never put a
// secret key here.
//
// providers: the sign-in buttons. Each must be enabled in Supabase (Authentication >
// Sign In / Providers); custom ones such as ORCID use the identifier given there.
window.COLOPHON = {
  url: "https://iaxohimkaenwydlzivij.supabase.co",
  key: "sb_publishable_OLm-jNnsziRG_l4hmkwV1w_0ZBc2Bqx",
  providers: [
    { id: "custom:orcid", label: "ORCID" },
    { id: "github", label: "GitHub" },
    { id: "google", label: "Google" },
  ],
  email: true,
};
