package http

import (
	"net/http"

	"github.com/go-chi/chi/v5"
)

// assetLinks tells Android that the cac app and this domain are the same service, so a password manager offers the
// login saved for the site inside the app. The fingerprint is the public one of the key that signs the releases.
const assetLinks = `[{"relation":["delegate_permission/common.get_login_creds"],"target":{"namespace":"android_app","package_name":"dev.gstudio.cac","sha256_cert_fingerprints":["89:D6:2B:12:FA:E6:94:DF:B4:69:D6:14:24:E0:97:58:93:DC:3F:EC:92:C2:92:60:D2:92:DB:0D:14:9F:8C:43"]}}]`

func mountAssetLinks(r chi.Router) {
	r.Get("/.well-known/assetlinks.json", func(w http.ResponseWriter, _ *http.Request) {
		w.Header().Set("Content-Type", "application/json")
		w.Header().Set("Cache-Control", "public, max-age=3600")
		_, _ = w.Write([]byte(assetLinks))
	})
}
