package repository

import (
	"fmt"
	"testing"
	"time"

	"gorm.io/driver/postgres"
	"gorm.io/gorm"
	"gorm.io/gorm/logger"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

func authorityDB(t *testing.T) *gorm.DB {
	t.Helper()
	if GetEnv("DB_HOST", "") == "" {
		t.Skip("no database configured")
	}
	dsn := func(name string) string {
		return fmt.Sprintf("host=%s port=%s user=%s password=%s dbname=%s sslmode=%s",
			GetEnv("DB_HOST", "localhost"), GetEnv("DB_PORT", "5432"),
			GetEnv("DB_USER", "postgres"), GetEnv("DB_PASSWORD", ""),
			name, GetEnv("DB_SSLMODE", "disable"))
	}
	admin, err := gorm.Open(postgres.Open(dsn(GetEnv("DB_NAME", "cac"))), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatalf("DB_HOST is set but the database does not answer (a skipped test is not a green one): %v", err)
	}
	name := fmt.Sprintf("cac_test_authority_%d", time.Now().UnixNano()%1_000_000)
	admin.Exec("DROP DATABASE IF EXISTS " + name)
	if err := admin.Exec("CREATE DATABASE " + name).Error; err != nil {
		t.Fatalf("DB_HOST is set but a throwaway database cannot be created: %v", err)
	}
	adminSQL, _ := admin.DB()
	db, err := gorm.Open(postgres.Open(dsn(name)), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if inner, _ := db.DB(); inner != nil {
			inner.Close()
		}
		admin.Exec("DROP DATABASE IF EXISTS " + name)
		adminSQL.Close()
	})
	if err := db.AutoMigrate(&domain.Organization{}, &domain.AuthorityRule{}); err != nil {
		t.Fatal(err)
	}
	if err := EnsureAuthorityIndexes(db); err != nil {
		t.Fatal(err)
	}
	return db
}

// La semilla se puede correr dos veces —al desplegar y en cada proceso que
// arranca— sin duplicar el mapa ni fallar. Y lo que ya reemplazó una persona
// no vuelve a entrar como vigente.
//
// Roturas que atrapa: quitar el índice parcial de la semilla (o el «ON
// CONFLICT DO NOTHING»): la segunda pasada duplica cada regla o revienta.
func TestTheSeedRunsTwiceWithoutDuplicating(t *testing.T) {
	db := authorityDB(t)
	repo := NewAuthorityRepository(db)
	seed, err := domain.LoadAuthoritySeed()
	if err != nil {
		t.Fatal(err)
	}
	if seed.Batch != "605-seed-1" {
		t.Fatalf("seed batch = %q: the rollback script deletes by 605-seed-1", seed.Batch)
	}
	n, err := repo.Seed("org-1", seed)
	if err != nil || n != int64(len(seed.Rules)) {
		t.Fatalf("first seed: %d rows, %v; want %d", n, err, len(seed.Rules))
	}
	rules, _ := repo.Rules("org-1")
	replaced := rules[0]
	if err := repo.CreateRule(&domain.AuthorityRule{OrgID: "org-1", Action: replaced.Action, Surface: replaced.Surface,
		Class: 4, OwnerKind: domain.OwnerTokenOwner, SupersedesID: replaced.ID, Why: "prueba"}); err != nil {
		t.Fatal(err)
	}
	n, err = repo.Seed("org-1", seed)
	if err != nil || n != 0 {
		t.Fatalf("second seed: %d rows, %v; want 0 and no error", n, err)
	}
	var total int64
	db.Model(&domain.AuthorityRule{}).Where("org_id = ?", "org-1").Count(&total)
	if total != int64(len(seed.Rules))+1 {
		t.Fatalf("%d rules after seeding twice, want %d", total, len(seed.Rules)+1)
	}
	all, _ := repo.Rules("org-1")
	current := domain.CurrentRules(all)
	for _, r := range current {
		if r.ID == replaced.ID {
			t.Fatal("the seed brought back a rule somebody replaced")
		}
	}
	// Otra organización recibe la suya entera.
	if n, err := repo.Seed("org-2", seed); err != nil || n != int64(len(seed.Rules)) {
		t.Fatalf("seed of another org: %d, %v", n, err)
	}
	// Y una regla sólo la reemplaza una.
	err = repo.CreateRule(&domain.AuthorityRule{OrgID: "org-1", Action: replaced.Action, Surface: replaced.Surface,
		Class: 4, OwnerKind: domain.OwnerTokenOwner, SupersedesID: replaced.ID, Why: "otra vez"})
	if err != ErrAuthorityRuleReplaced {
		t.Fatalf("replacing an already replaced rule: %v, want authority-rule-replaced", err)
	}
}

// An org seeded with 605-seed-1 receives only the missing 605-seed-2 rules on
// the next seed pass, without overwriting or duplicating custom user-edited rules.
func TestAdditiveSeedMigratesWithoutOverwritingCustomRules(t *testing.T) {
	db := authorityDB(t)
	repo := NewAuthorityRepository(db)
	fullSeed, err := domain.LoadAuthoritySeed()
	if err != nil {
		t.Fatal(err)
	}
	var v1Rules []domain.AuthoritySeedRule
	var v2Rules []domain.AuthoritySeedRule
	for _, r := range fullSeed.Rules {
		if r.Batch == "605-seed-2" {
			v2Rules = append(v2Rules, r)
		} else {
			v1Rules = append(v1Rules, r)
		}
	}
	if len(v1Rules) == 0 || len(v2Rules) == 0 {
		t.Fatalf("expected both 605-seed-1 (%d) and 605-seed-2 (%d) rules", len(v1Rules), len(v2Rules))
	}
	v1Seed := domain.AuthoritySeed{Batch: fullSeed.Batch, Rules: v1Rules}
	n, err := repo.Seed("org-1", v1Seed)
	if err != nil || n != int64(len(v1Rules)) {
		t.Fatalf("initial v1 seed: %d, %v", n, err)
	}
	// User adds a custom rule for one of the v2 (action, surface) pairs before v2 runs.
	custom := &domain.AuthorityRule{
		OrgID:       "org-1",
		Action:      "decision.stack",
		Surface:     "internal:*",
		Class:       3,
		OwnerKind:   domain.OwnerTaskAssignee,
		Why:         "custom team policy before seed v2",
		CreatedByID: "u-ana",
	}
	if err := repo.CreateRule(custom); err != nil {
		t.Fatal(err)
	}

	// Now full seed (v1 + v2) runs: v1 and the custom (decision.stack, internal:*) are skipped.
	added, err := repo.Seed("org-1", fullSeed)
	if err != nil {
		t.Fatal(err)
	}
	wantAdded := int64(len(v2Rules) - 1)
	if added != wantAdded {
		t.Fatalf("additive seed inserted %d rows, want %d", added, wantAdded)
	}

	all, err := repo.Rules("org-1")
	if err != nil {
		t.Fatal(err)
	}
	current := domain.CurrentRules(all)
	var foundCustom, foundForbidden bool
	stackInternalCount := 0
	for _, r := range current {
		if r.Action == "decision.stack" && r.Surface == "internal:*" {
			stackInternalCount++
			if r.ID == custom.ID && r.Class == 3 && r.SeedBatch == "" {
				foundCustom = true
			}
		}
		if r.Action == "decision.stack" && r.Surface == "client:*" && r.Locked && r.OwnerKind == domain.OwnerForbidden {
			foundForbidden = true
		}
	}
	if stackInternalCount != 1 || !foundCustom {
		t.Fatalf("custom rule was clobbered or duplicated (count=%d, foundCustom=%v)", stackInternalCount, foundCustom)
	}
	if !foundForbidden {
		t.Fatal("missing 605-seed-2 rule for decision.stack on client:*")
	}

	// Running the full seed again inserts 0 rows.
	again, err := repo.Seed("org-1", fullSeed)
	if err != nil || again != 0 {
		t.Fatalf("repeat seed inserted %d rows (%v), want 0", again, err)
	}
}
