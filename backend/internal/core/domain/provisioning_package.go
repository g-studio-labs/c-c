package domain

import (
	"errors"
	"net/url"
	"regexp"
	"strings"
)

// ProvisioningPackage: an organization's playbooks folder, kept in cac so a
// server can be provisioned from a computer that does not have it. Its content
// lives in immutable versions.
type ProvisioningPackage struct {
	BaseModel
	OrgID       string `gorm:"type:varchar(36);not null;uniqueIndex:idx_provisioning_package_name" json:"orgId"`
	Name        string `gorm:"type:varchar(100);not null;uniqueIndex:idx_provisioning_package_name" json:"name"`
	Description string `gorm:"type:text" json:"description"`
	CreatedBy   string `gorm:"type:varchar(36);not null" json:"createdBy"`
}

// ProvisioningPackageVersion is never edited. The same content is the same
// version: (package, hash) is unique.
type ProvisioningPackageVersion struct {
	BaseModel
	PackageID string `gorm:"type:varchar(36);not null;uniqueIndex:idx_provisioning_package_seq;uniqueIndex:idx_provisioning_package_hash" json:"packageId"`
	Seq       int    `gorm:"not null;uniqueIndex:idx_provisioning_package_seq" json:"seq"`
	Hash      string `gorm:"type:varchar(64);not null;uniqueIndex:idx_provisioning_package_hash" json:"hash"`
	// Decompressed bytes and number of entries.
	Size      int `gorm:"not null" json:"size"`
	FileCount int `gorm:"not null" json:"fileCount"`
	// Where it came from, as the publisher says it.
	Repo   string `gorm:"type:varchar(300)" json:"repo,omitempty"`
	Commit string `gorm:"type:varchar(64)" json:"commit,omitempty"`
	// Against the version that was the latest when this one was published.
	Changes []PackageChange `gorm:"type:jsonb;serializer:json" json:"changes,omitempty"`
	Files   []PackageFile   `gorm:"type:jsonb;serializer:json" json:"files,omitempty"`
	// From the manifest: what there is to choose from.
	Playbooks []PackagePlaybook `gorm:"type:jsonb;serializer:json" json:"playbooks"`
	// The canonical tar.gz; it only leaves through the download route.
	Archive   []byte `gorm:"type:bytea;not null" json:"-"`
	CreatedBy string `gorm:"type:varchar(36);not null" json:"createdBy"`
	// app | mcp: a person, or an agent with a token.
	Source string `gorm:"type:varchar(10);not null" json:"source"`
	Note   string `gorm:"type:text" json:"note,omitempty"`
}

type CreateProvisioningPackageRequest struct {
	Name        string `json:"name"        validate:"required,min=1,max=100"`
	Description string `json:"description" validate:"max=2000"`
}

type PublishPackageVersionRequest struct {
	// The tar.gz, base64 in JSON.
	Archive []byte `json:"archive" validate:"required"`
	Repo    string `json:"repo"    validate:"max=300"`
	Commit  string `json:"commit"  validate:"max=64"`
	Note    string `json:"note"    validate:"max=500"`
}

type PackageVersionResponse struct {
	ProvisioningPackageVersion
	CreatedByName string `json:"createdByName"`
}

type PackageResponse struct {
	ProvisioningPackage
	// Without its file list.
	Current *PackageVersionResponse `json:"current"`
}

type PackageDetail struct {
	ProvisioningPackage
	Versions []PackageVersionResponse `json:"versions"`
}

type PublishedVersion struct {
	PackageVersionResponse
	// False when that content was already published: nothing was written.
	Created bool `json:"created"`
}

// ConfigPackage: the version a server's config points to.
type ConfigPackage struct {
	ID   string `json:"id"`
	Name string `json:"name"`
	Seq  int    `json:"seq"`
	Hash string `json:"hash"`
	// app | mcp: who published that version.
	Source string `json:"source"`
}

var (
	ErrBadPackageOrigin  = errors.New("bad-package-origin")
	ErrBadPackageName    = errors.New("bad-package-name")
	ErrPackageIDRequired = errors.New("package-id-required")
	// What a run or a rehearsal says it used is not what was asked for.
	ErrPackageMismatch = errors.New("package-mismatch")
)

var commitPattern = regexp.MustCompile(`^[0-9a-f]{7,64}$`)

// ValidatePackageOrigin: the commit is a commit, and the repo URL carries no
// credentials (`https://user:token@host/…` is how one usually leaks).
func ValidatePackageOrigin(repo, commit string) error {
	if commit != "" && !commitPattern.MatchString(commit) {
		return ErrBadPackageOrigin
	}
	// `user:password@host/path`, without a scheme.
	if at := strings.LastIndex(repo, "@"); at >= 0 && !strings.Contains(repo, "://") && strings.Contains(repo[:at], ":") {
		return ErrBadPackageOrigin
	}
	if strings.Contains(repo, "://") {
		u, err := url.Parse(repo)
		if err != nil {
			return ErrBadPackageOrigin
		}
		if _, has := u.User.Password(); has || (u.User != nil && strings.HasPrefix(u.Scheme, "http")) {
			return ErrBadPackageOrigin
		}
	}
	if knownToken.MatchString(repo) {
		return ErrBadPackageOrigin
	}
	return nil
}
