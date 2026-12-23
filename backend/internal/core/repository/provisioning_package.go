package repository

import (
	"errors"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"gorm.io/gorm"
	"gorm.io/gorm/clause"
	"gorm.io/gorm/logger"
)

var (
	ErrPackageNotFound        = errors.New("provisioning-package-not-found")
	ErrPackageVersionNotFound = errors.New("provisioning-package-version-not-found")
	ErrPackageNameTaken       = errors.New("provisioning-package-name-taken")
)

// ProvisioningPackageRepository: packages and their immutable versions.
type ProvisioningPackageRepository struct{ db *gorm.DB }

func NewProvisioningPackageRepository(db *gorm.DB) *ProvisioningPackageRepository {
	return &ProvisioningPackageRepository{db: db}
}

func (r *ProvisioningPackageRepository) Create(p *domain.ProvisioningPackage) error {
	// The unique index decides, so two at once get one package and one 409.
	res := r.db.Clauses(clause.OnConflict{DoNothing: true}).Create(p)
	if res.Error == nil && res.RowsAffected == 0 {
		return ErrPackageNameTaken
	}
	return res.Error
}

// Package: only if it belongs to that organization.
func (r *ProvisioningPackageRepository) Package(orgID, id string) (*domain.ProvisioningPackage, error) {
	var p domain.ProvisioningPackage
	err := r.db.First(&p, "id = ? AND org_id = ?", id, orgID).Error
	if errors.Is(err, gorm.ErrRecordNotFound) {
		return nil, ErrPackageNotFound
	}
	return &p, err
}

// Publish appends v, unless the package already has that content: then v
// becomes the stored version and nothing is written. The package row is locked
// so two publications at once get 4 and 5.
func (r *ProvisioningPackageRepository) Publish(v *domain.ProvisioningPackageVersion) (created bool, err error) {
	err = r.db.Transaction(func(tx *gorm.DB) error {
		var p domain.ProvisioningPackage
		if err := tx.Clauses(clause.Locking{Strength: "UPDATE"}).Select("id").First(&p, "id = ?", v.PackageID).Error; err != nil {
			return err
		}
		var same []domain.ProvisioningPackageVersion
		if err := tx.Omit("archive").Where("package_id = ? AND hash = ?", v.PackageID, v.Hash).Limit(1).Find(&same).Error; err != nil {
			return err
		}
		if len(same) > 0 {
			*v = same[0]
			return nil
		}
		var last []domain.ProvisioningPackageVersion
		if err := tx.Omit("archive").Where("package_id = ?", v.PackageID).Order("seq DESC").Limit(1).Find(&last).Error; err != nil {
			return err
		}
		var prev []domain.PackageFile
		v.Seq = 1
		if len(last) > 0 {
			prev, v.Seq = last[0].Files, last[0].Seq+1
		}
		v.Changes = domain.DiffPackageFiles(prev, v.Files)
		created = true
		// The statement carries the whole archive: it stays out of the logs
		// even when it fails or is slow.
		return tx.Session(&gorm.Session{Logger: logger.Discard}).Create(v).Error
	})
	return created, err
}

// Version: one by number, or the latest (seq == 0), without the archive.
func (r *ProvisioningPackageRepository) Version(packageID string, seq int) (*domain.PackageVersionResponse, error) {
	q := r.db.Omit("archive").Where("package_id = ?", packageID)
	if seq > 0 {
		q = q.Where("seq = ?", seq)
	}
	var rows []domain.ProvisioningPackageVersion
	if err := q.Order("seq DESC").Limit(1).Find(&rows).Error; err != nil {
		return nil, err
	}
	if len(rows) == 0 {
		return nil, ErrPackageVersionNotFound
	}
	out, err := r.withNames(rows)
	if err != nil {
		return nil, err
	}
	return &out[0], nil
}

// Versions: newest first, without file lists or changes.
func (r *ProvisioningPackageRepository) Versions(packageID string) ([]domain.PackageVersionResponse, error) {
	var rows []domain.ProvisioningPackageVersion
	if err := r.db.Omit("archive", "files", "changes").Where("package_id = ?", packageID).
		Order("seq DESC").Find(&rows).Error; err != nil {
		return nil, err
	}
	return r.withNames(rows)
}

func (r *ProvisioningPackageRepository) Packages(orgID string) ([]domain.PackageResponse, error) {
	var ps []domain.ProvisioningPackage
	if err := r.db.Where("org_id = ?", orgID).Order("name").Find(&ps).Error; err != nil {
		return nil, err
	}
	out := make([]domain.PackageResponse, 0, len(ps))
	for _, p := range ps {
		vs, err := r.Versions(p.ID)
		if err != nil {
			return nil, err
		}
		resp := domain.PackageResponse{ProvisioningPackage: p}
		if len(vs) > 0 {
			resp.Current = &vs[0]
		}
		out = append(out, resp)
	}
	return out, nil
}

// Archive: the stored tar.gz of a version.
func (r *ProvisioningPackageRepository) Archive(packageID string, seq int) (*domain.ProvisioningPackageVersion, error) {
	var rows []domain.ProvisioningPackageVersion
	if err := r.db.Select("hash", "seq", "archive").Where("package_id = ? AND seq = ?", packageID, seq).
		Limit(1).Find(&rows).Error; err != nil {
		return nil, err
	}
	if len(rows) == 0 {
		return nil, ErrPackageVersionNotFound
	}
	return &rows[0], nil
}

func (r *ProvisioningPackageRepository) withNames(rows []domain.ProvisioningPackageVersion) ([]domain.PackageVersionResponse, error) {
	names, err := (&ServerConfigRepository{db: r.db}).names(collect(rows, func(v domain.ProvisioningPackageVersion) string { return v.CreatedBy }))
	if err != nil {
		return nil, err
	}
	out := make([]domain.PackageVersionResponse, len(rows))
	for i, v := range rows {
		out[i] = domain.PackageVersionResponse{ProvisioningPackageVersion: v, CreatedByName: names[v.CreatedBy]}
	}
	return out, nil
}
