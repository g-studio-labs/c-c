package service

import (
	"strings"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// ProvisioningPackageService: an organization's playbook packages. Every read
// starts from (org, package): another organization's is simply not found.
type ProvisioningPackageService struct {
	repo *repository.ProvisioningPackageRepository
}

func NewProvisioningPackageService(repo *repository.ProvisioningPackageRepository) *ProvisioningPackageService {
	return &ProvisioningPackageService{repo: repo}
}

func (s *ProvisioningPackageService) Create(orgID string, user *domain.ClaimsJWT, req domain.CreateProvisioningPackageRequest) (*domain.ProvisioningPackage, error) {
	name := strings.TrimSpace(req.Name)
	if name == "" {
		return nil, domain.ErrBadPackageName
	}
	p := &domain.ProvisioningPackage{OrgID: orgID, Name: name, Description: req.Description, CreatedBy: user.UserID}
	if err := s.repo.Create(p); err != nil {
		return nil, err
	}
	return p, nil
}

func (s *ProvisioningPackageService) List(orgID string) ([]domain.PackageResponse, error) {
	return s.repo.Packages(orgID)
}

func (s *ProvisioningPackageService) Detail(orgID, id string) (*domain.PackageDetail, error) {
	p, err := s.repo.Package(orgID, id)
	if err != nil {
		return nil, err
	}
	vs, err := s.repo.Versions(id)
	if err != nil {
		return nil, err
	}
	return &domain.PackageDetail{ProvisioningPackage: *p, Versions: vs}, nil
}

func (s *ProvisioningPackageService) Publish(orgID, id string, user *domain.ClaimsJWT, req domain.PublishPackageVersionRequest) (*domain.PublishedVersion, error) {
	if _, err := s.repo.Package(orgID, id); err != nil {
		return nil, err
	}
	if err := domain.ValidatePackageOrigin(req.Repo, req.Commit); err != nil {
		return nil, err
	}
	bundle, err := domain.InspectPackage(req.Archive)
	if err != nil {
		return nil, err
	}
	v := &domain.ProvisioningPackageVersion{
		PackageID: id, Hash: bundle.Hash, Size: bundle.Size, FileCount: len(bundle.Files),
		Files: bundle.Files, Playbooks: bundle.Playbooks, Archive: bundle.Archive, Repo: req.Repo, Commit: req.Commit,
		CreatedBy: user.UserID, Source: source(user), Note: strings.TrimSpace(req.Note),
	}
	created, err := s.repo.Publish(v)
	if err != nil {
		return nil, err
	}
	out, err := s.repo.Version(id, v.Seq)
	if err != nil {
		return nil, err
	}
	return &domain.PublishedVersion{PackageVersionResponse: *out, Created: created}, nil
}

func (s *ProvisioningPackageService) Version(orgID, id string, seq int) (*domain.PackageVersionResponse, error) {
	if _, err := s.repo.Package(orgID, id); err != nil {
		return nil, err
	}
	return s.repo.Version(id, seq)
}

func (s *ProvisioningPackageService) Archive(orgID, id string, seq int) (*domain.ProvisioningPackageVersion, error) {
	if _, err := s.repo.Package(orgID, id); err != nil {
		return nil, err
	}
	return s.repo.Archive(id, seq)
}
