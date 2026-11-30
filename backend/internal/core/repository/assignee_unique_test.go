package repository_test

import (
	"fmt"
	"testing"

	"github.com/guz-studio/cac/backend/internal/core/repository"
	"gorm.io/driver/postgres"
	"gorm.io/gorm"
	"gorm.io/gorm/logger"
)

// Una persona es responsable de una tarea una vez (command-and-control-606).
// La tabla se hereda de `task_assignees` y nada en el arranque garantizaba que
// tuviera la clave; y AddAssignee contaba y luego insertaba, así que dos
// reclamos a la vez dejaban dos filas iguales.
//
// Roturas que atrapa: no crear el índice; crearlo de forma que un arranque
// sobre filas repetidas reviente en vez de decirlo; o que AddAssignee vuelva a
// duplicar o a dejar la tarea sin principal.
func TestAssigneesAreUniquePerTask(t *testing.T) {
	db, cleanup := assigneeDB(t)
	defer cleanup()
	repo := repository.NewTaskRepository(db)

	// Como la tabla heredada: sin clave, y con un repetido de antes.
	if err := db.Exec(`CREATE TABLE item_assignees (item_id varchar(36), user_id varchar(36), "primary" boolean DEFAULT false)`).Error; err != nil {
		t.Fatal(err)
	}
	for i := 0; i < 2; i++ {
		if err := db.Exec(`INSERT INTO item_assignees (item_id, user_id) VALUES ('t1', 'ana')`).Error; err != nil {
			t.Fatal(err)
		}
	}
	if err := repository.EnsureAssigneeUniqueIndex(db); err == nil {
		t.Fatal("sobre filas repetidas el índice no se puede crear, y tiene que decirlo")
	}
	var n int64
	db.Raw(`SELECT COUNT(*) FROM pg_indexes WHERE indexname = 'idx_item_assignees_item_user'`).Scan(&n)
	if n != 0 {
		t.Fatal("un intento fallido no deja un índice a medias")
	}

	// Quitados los repetidos (el script de la 606), el siguiente arranque lo crea.
	if err := db.Exec(`DELETE FROM item_assignees`).Error; err != nil {
		t.Fatal(err)
	}
	if err := repository.EnsureAssigneeUniqueIndex(db); err != nil {
		t.Fatal(err)
	}
	if err := repository.EnsureAssigneeUniqueIndex(db); err != nil {
		t.Fatalf("correrlo dos veces no falla: %v", err)
	}
	if err := db.Exec(`INSERT INTO item_assignees (item_id, user_id) VALUES ('t1', 'ana'), ('t1', 'ana')`).Error; err == nil {
		t.Fatal("con el índice, la misma persona no entra dos veces en la misma tarea")
	}

	for i := 0; i < 2; i++ {
		if err := repo.AddAssignee("t2", "ana"); err != nil {
			t.Fatal(err)
		}
	}
	if err := repo.AddAssignee("t2", "bea"); err != nil {
		t.Fatal(err)
	}
	var rows []struct {
		UserID  string
		Primary bool
	}
	db.Raw(`SELECT user_id, "primary" FROM item_assignees WHERE item_id = 't2' ORDER BY user_id`).Scan(&rows)
	if len(rows) != 2 || rows[0].UserID != "ana" || !rows[0].Primary || rows[1].Primary {
		t.Fatalf("Ana una vez y principal, Bea después: %+v", rows)
	}
}

func assigneeDB(t *testing.T) (*gorm.DB, func()) {
	t.Helper()
	loadEnvFile("../../../.env")
	if repository.GetEnv("DB_HOST", "") == "" {
		t.Skip("no database configured")
	}
	dsn := func(name string) string {
		return fmt.Sprintf("host=%s port=%s user=%s password=%s dbname=%s sslmode=%s",
			repository.GetEnv("DB_HOST", "localhost"), repository.GetEnv("DB_PORT", "5432"),
			repository.GetEnv("DB_USER", "postgres"), repository.GetEnv("DB_PASSWORD", ""),
			name, repository.GetEnv("DB_SSLMODE", "disable"))
	}
	admin, err := gorm.Open(postgres.Open(dsn(repository.GetEnv("DB_NAME", "cac"))), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatalf("DB_HOST is set but the database does not answer (a skipped test is not a green one): %v", err)
	}
	const name = "cac_test_assignee_unique"
	admin.Exec("DROP DATABASE IF EXISTS " + name)
	if err := admin.Exec("CREATE DATABASE " + name).Error; err != nil {
		t.Fatalf("DB_HOST is set but a throwaway database cannot be created: %v", err)
	}
	adminSQL, _ := admin.DB()
	db, err := gorm.Open(postgres.Open(dsn(name)), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatal(err)
	}
	return db, func() {
		if inner, _ := db.DB(); inner != nil {
			inner.Close()
		}
		admin.Exec("DROP DATABASE IF EXISTS " + name)
		adminSQL.Close()
	}
}
