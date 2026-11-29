package repository

import (
	"fmt"
	"slices"
	"testing"
	"time"

	"gorm.io/driver/postgres"
	"gorm.io/gorm"
	"gorm.io/gorm/logger"

	"github.com/guz-studio/cac/backend/internal/core/domain"
)

func voiceRingDB(t *testing.T) *gorm.DB {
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
	const name = "cac_test_voice_rings"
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
	if err := db.AutoMigrate(&domain.OpenRing{}); err != nil {
		t.Fatal(err)
	}
	return db
}

// Los timbres abiertos: a quién avisar cuando la persona llamada entra.
//
// Roturas que atrapa: avisar de un timbre ya caducado (quien llamaba ya ve «no
// contestó» y se fue); que colgar o rechazar no lo cierre en uno de los dos
// sentidos (quien colgó recibiría «contestado» después); que contestar no lo
// cierre (un segundo pase volvería a avisar); mezclar salas o personas; que
// volver a llamar no renueve el plazo.
func TestOpenRingsAnswerOnlyWhatStillRings(t *testing.T) {
	r := NewRingRepository(voiceRingDB(t))
	t0 := time.Date(2026, 11, 29, 12, 0, 0, 0, time.UTC)
	until := t0.Add(20 * time.Second)
	must := func(err error) {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
	}
	answered := func(room, callee string, at time.Time) []string {
		t.Helper()
		got, err := r.Answered(room, callee, at)
		must(err)
		return got
	}

	must(r.Ring("voice:a", "u-bea", "u-ana", t0, until))
	must(r.Ring("voice:a", "u-bea", "u-dani", t0, until))
	must(r.Ring("voice:b", "u-bea", "u-eva", t0, until))
	must(r.Ring("voice:a", "u-luis", "u-eva", t0, until.Add(time.Hour)))
	got := answered("voice:a", "u-bea", t0.Add(time.Second))
	if len(got) != 2 || !slices.Contains(got, "u-ana") || !slices.Contains(got, "u-dani") {
		t.Fatalf("entró a la sala a: avisa a quien la llamaba ahí, y sólo a ellos: %v", got)
	}
	if again := answered("voice:a", "u-bea", t0.Add(2*time.Second)); len(again) != 0 {
		t.Fatalf("contestado una vez, no se vuelve a avisar: %v", again)
	}
	if other := answered("voice:b", "u-bea", t0.Add(time.Second)); len(other) != 1 || other[0] != "u-eva" {
		t.Fatalf("el timbre de otra sala sigue abierto: %v", other)
	}

	must(r.Ring("voice:a", "u-bea", "u-ana", t0, until))
	if late := answered("voice:a", "u-bea", until); len(late) != 0 {
		t.Fatalf("un timbre caducado ya no se contesta: %v", late)
	}
	must(r.Ring("voice:a", "u-bea", "u-ana", t0, until))
	must(r.Ring("voice:a", "u-bea", "u-ana", t0, until.Add(time.Minute))) // volvió a llamar
	if renewed := answered("voice:a", "u-bea", until.Add(time.Second)); len(renewed) != 1 {
		t.Fatalf("volver a llamar renueva el plazo: %v", renewed)
	}

	must(r.Ring("voice:a", "u-bea", "u-ana", t0, until))
	must(r.HangUp("voice:a", "u-ana", "u-bea")) // colgó quien llamaba
	must(r.Ring("voice:a", "u-bea", "u-dani", t0, until))
	must(r.HangUp("voice:a", "u-bea", "u-dani")) // rechazó la llamada
	if gone := answered("voice:a", "u-bea", t0.Add(time.Second)); len(gone) != 0 {
		t.Fatalf("colgar o rechazar cierra el timbre: %v", gone)
	}
	if luis := answered("voice:a", "u-luis", t0.Add(time.Second)); len(luis) != 1 {
		t.Fatalf("lo de otra persona en la misma sala no se toca: %v", luis)
	}
}

// Un timbre que nadie contestó ni colgó (se rindió solo, o la réplica que lo
// apuntó murió) sale de la tabla con el siguiente timbre, de cualquier sala.
//
// Rotura que atrapa: no barrer al timbrar, con lo que la tabla sólo crece en
// las salas en las que nadie vuelve a entrar.
func TestAnExpiredRingLeavesTheTable(t *testing.T) {
	db := voiceRingDB(t)
	r := NewRingRepository(db)
	t0 := time.Date(2026, 11, 29, 12, 0, 0, 0, time.UTC)
	if err := r.Ring("voice:a", "u-bea", "u-ana", t0, t0.Add(20*time.Second)); err != nil {
		t.Fatal(err)
	}
	later := t0.Add(time.Minute)
	if err := r.Ring("voice:b", "u-luis", "u-eva", later, later.Add(20*time.Second)); err != nil {
		t.Fatal(err)
	}
	var left []domain.OpenRing
	db.Find(&left)
	if len(left) != 1 || left[0].Room != "voice:b" {
		t.Fatalf("el caducado de otra sala se queda en la tabla: %+v", left)
	}
}
