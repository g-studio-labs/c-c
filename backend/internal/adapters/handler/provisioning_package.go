package handler

import (
	"encoding/base64"
	"errors"
	"net/http"
	"strconv"

	"github.com/go-chi/chi/v5"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

// The upload in base64, plus the other fields.
var maxPublishBody = int64(base64.StdEncoding.EncodedLen(domain.MaxPackageArchiveBytes) + 8<<10)

// ProvisioningPackageHandler: reading is for anyone in the organization;
// publishing asks for what saving a server's config asks for (admin, or a
// token with `servers:manage`).
type ProvisioningPackageHandler struct {
	svc *service.ProvisioningPackageService
}

func NewProvisioningPackageHandler(svc *service.ProvisioningPackageService) *ProvisioningPackageHandler {
	return &ProvisioningPackageHandler{svc: svc}
}

func packageError(w http.ResponseWriter, err error) {
	var rejection *domain.PackageRejection
	switch {
	case errors.As(err, &rejection):
		SendResult(w, http.StatusBadRequest, domain.APIResponse[*domain.PackageRejection]{
			Message: "Package rejected", Error: domain.ErrPackageRejected.Error(), Data: rejection,
		})
	case errors.Is(err, domain.ErrBadPackageOrigin), errors.Is(err, domain.ErrBadPackageName):
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", err.Error())
	case errors.Is(err, repository.ErrPackageNotFound), errors.Is(err, repository.ErrPackageVersionNotFound):
		SendErrorResponse(w, http.StatusNotFound, "Not found", err.Error())
	case errors.Is(err, repository.ErrPackageNameTaken):
		SendErrorResponse(w, http.StatusConflict, "Name taken", err.Error())
	default:
		// The cause stays on the server: a database error can quote the row.
		SendErrorResponse(w, http.StatusInternalServerError, "Provisioning package failed", "package-failed")
	}
}

func (h *ProvisioningPackageHandler) List(w http.ResponseWriter, r *http.Request) {
	orgID, ok := scopeOrg(w, r, domain.OrgRoleViewer)
	if !ok {
		return
	}
	out, err := h.svc.List(orgID)
	if err != nil {
		packageError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[[]domain.PackageResponse]{Success: true, Data: out})
}

func (h *ProvisioningPackageHandler) Create(w http.ResponseWriter, r *http.Request) {
	orgID, ok := scopeOrg(w, r, domain.OrgRoleAdmin)
	if !ok {
		return
	}
	user, _ := currentUser(r)
	req, err := ValidateStrictRequest[domain.CreateProvisioningPackageRequest](r)
	if err != nil {
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", "invalid-body")
		return
	}
	out, err := h.svc.Create(orgID, user, req)
	if err != nil {
		packageError(w, err)
		return
	}
	SendResult(w, http.StatusCreated, domain.APIResponse[*domain.ProvisioningPackage]{Success: true, Data: out})
}

func (h *ProvisioningPackageHandler) Get(w http.ResponseWriter, r *http.Request) {
	orgID, ok := scopeOrg(w, r, domain.OrgRoleViewer)
	if !ok {
		return
	}
	out, err := h.svc.Detail(orgID, chi.URLParam(r, "pkgId"))
	if err != nil {
		packageError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.PackageDetail]{Success: true, Data: out})
}

func (h *ProvisioningPackageHandler) Publish(w http.ResponseWriter, r *http.Request) {
	orgID, ok := scopeOrg(w, r, domain.OrgRoleAdmin)
	if !ok {
		return
	}
	user, _ := currentUser(r)
	r.Body = http.MaxBytesReader(w, r.Body, maxPublishBody)
	req, err := ValidateStrictRequest[domain.PublishPackageVersionRequest](r)
	if err != nil {
		var tooLarge *http.MaxBytesError
		if errors.As(err, &tooLarge) {
			SendErrorResponse(w, http.StatusRequestEntityTooLarge, "Package too large", domain.ViolationTooLarge)
			return
		}
		SendErrorResponse(w, http.StatusBadRequest, "Invalid request", "invalid-body")
		return
	}
	out, err := h.svc.Publish(orgID, chi.URLParam(r, "pkgId"), user, req)
	if err != nil {
		packageError(w, err)
		return
	}
	status := http.StatusOK
	if out.Created {
		status = http.StatusCreated
	}
	SendResult(w, status, domain.APIResponse[*domain.PublishedVersion]{Success: true, Data: out})
}

func versionParam(w http.ResponseWriter, r *http.Request) (int, bool) {
	seq, err := strconv.Atoi(chi.URLParam(r, "seq"))
	if err != nil || seq < 1 {
		packageError(w, repository.ErrPackageVersionNotFound)
		return 0, false
	}
	return seq, true
}

func (h *ProvisioningPackageHandler) Version(w http.ResponseWriter, r *http.Request) {
	orgID, ok := scopeOrg(w, r, domain.OrgRoleViewer)
	if !ok {
		return
	}
	seq, ok := versionParam(w, r)
	if !ok {
		return
	}
	out, err := h.svc.Version(orgID, chi.URLParam(r, "pkgId"), seq)
	if err != nil {
		packageError(w, err)
		return
	}
	SendResult(w, http.StatusOK, domain.APIResponse[*domain.PackageVersionResponse]{Success: true, Data: out})
}

func (h *ProvisioningPackageHandler) Download(w http.ResponseWriter, r *http.Request) {
	orgID, ok := scopeOrg(w, r, domain.OrgRoleViewer)
	if !ok {
		return
	}
	seq, ok := versionParam(w, r)
	if !ok {
		return
	}
	v, err := h.svc.Archive(orgID, chi.URLParam(r, "pkgId"), seq)
	if err != nil {
		packageError(w, err)
		return
	}
	w.Header().Set("Content-Type", "application/gzip")
	w.Header().Set("Content-Length", strconv.Itoa(len(v.Archive)))
	w.Header().Set("Content-Disposition", `attachment; filename="package-`+strconv.Itoa(v.Seq)+`.tar.gz"`)
	w.Header().Set("X-Package-Hash", v.Hash)
	_, _ = w.Write(v.Archive)
}
