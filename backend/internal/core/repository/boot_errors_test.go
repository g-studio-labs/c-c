package repository_test

import (
	"testing"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// El arranque dejaba dos [Error] en cada despliegue (command-and-control-579):
// el índice de la sala general fallaba con «column "deleted_at" does not
// exist» y no se creó nunca, y la siembra de la organización base chocaba con
// idx_organizations_slug.
//
// Roturas que atrapa: volver a ponerle `deleted_at` al índice (la tabla no la
// tiene); que el índice no haga su trabajo (una sala general por organización,
// y los espacios normales sin límite); y que la siembra, con la organización
// vieja y la actual a la vez, falle en vez de dejarlas como están.
func TestTheGeneralSpaceIndexIsCreatedAndHoldsOnePerOrg(t *testing.T) {
	db, cleanup := assigneeDB(t)
	defer cleanup()
	if err := db.AutoMigrate(&domain.TaskSpace{}); err != nil {
		t.Fatal(err)
	}
	if err := repository.EnsureGeneralSpaceIndex(db); err != nil {
		t.Fatalf("el índice no se crea: %v", err)
	}
	if err := repository.EnsureGeneralSpaceIndex(db); err != nil {
		t.Fatalf("correrlo dos veces no falla: %v", err)
	}

	add := func(id, org, kind string) error {
		return db.Create(&domain.TaskSpace{BaseModel: domain.BaseModel{ID: id}, OrgID: org, Name: id, Kind: kind}).Error
	}
	if err := add("g1", "org-a", "general"); err != nil {
		t.Fatal(err)
	}
	if err := add("g2", "org-a", "general"); err == nil {
		t.Error("dos salas generales en la misma organización no deberían caber")
	}
	if err := add("g3", "org-b", "general"); err != nil {
		t.Errorf("otra organización tiene su propia sala general: %v", err)
	}
	for _, id := range []string{"n1", "n2"} {
		if err := add(id, "org-a", ""); err != nil {
			t.Errorf("los espacios normales no participan del índice: %v", err)
		}
	}
}

func TestSeedingTheBaseOrgIsQuietWhenTheOldAndTheNewBothExist(t *testing.T) {
	db, cleanup := assigneeDB(t)
	defer cleanup()
	if err := db.AutoMigrate(&domain.Organization{}); err != nil {
		t.Fatal(err)
	}
	mk := func(id, slug string) {
		o := domain.Organization{Name: slug}
		o.ID, o.Slug = id, slug
		if err := db.Create(&o).Error; err != nil {
			t.Fatal(err)
		}
	}
	count := func() (n int64) { db.Model(&domain.Organization{}).Count(&n); return }

	// Una instalación vacía: se siembra la base.
	org, err := repository.SeedBaseOrg(db)
	if err != nil || org.Slug != "dwit-mexico" || count() != 1 {
		t.Fatalf("instalación vacía: %+v, %v, %d orgs", org, err, count())
	}
	baseID := org.ID

	// Otra vez: nada que hacer.
	if org, err = repository.SeedBaseOrg(db); err != nil || org.ID != baseID || count() != 1 {
		t.Fatalf("segundo arranque: %+v, %v, %d orgs", org, err, count())
	}

	// Existen la vieja y la actual: no se renombra una sobre otra, no hay error,
	// no se crea una tercera y la base sigue siendo la actual.
	mk("old-default", "default")
	mk("old-gstudio", "g-studio")
	if org, err = repository.SeedBaseOrg(db); err != nil {
		t.Fatalf("con la vieja y la actual a la vez la siembra falla: %v", err)
	}
	if org.ID != baseID || count() != 3 {
		t.Fatalf("debía quedar como estaba: base %s, %d orgs", org.ID, count())
	}
}

func TestSeedingTheBaseOrgRenamesTheLegacyOneInPlace(t *testing.T) {
	db, cleanup := assigneeDB(t)
	defer cleanup()
	if err := db.AutoMigrate(&domain.Organization{}); err != nil {
		t.Fatal(err)
	}
	o := domain.Organization{Name: "G Studio"}
	o.ID, o.Slug = "legacy-id", "g-studio"
	if err := db.Create(&o).Error; err != nil {
		t.Fatal(err)
	}
	org, err := repository.SeedBaseOrg(db)
	if err != nil {
		t.Fatal(err)
	}
	var n int64
	db.Model(&domain.Organization{}).Count(&n)
	if org.ID != "legacy-id" || org.Slug != "dwit-mexico" || n != 1 {
		t.Fatalf("la vieja se renombra con su id, sin crear otra: %+v, %d orgs", org, n)
	}
}
