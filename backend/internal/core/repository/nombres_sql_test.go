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

// El nombre que sale por el chat y por los directos.
//
// La expresión es SQL, así que el compilador no dice nada de ella: sólo una base
// de datos puede contestar si devuelve «Romanshk Volkov» o «rvolkov». Y el caso
// que importa es el segundo — la fila **con el nombre vacío**, que es por lo que
// se usa `NULLIF` y no un `COALESCE` a secas.
func TestElNombreQueSeEnsena(t *testing.T) {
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
	const name = "cac_test_nombres"
	admin.Exec("DROP DATABASE IF EXISTS " + name)
	if err := admin.Exec("CREATE DATABASE " + name).Error; err != nil {
		t.Fatalf("DB_HOST is set but a throwaway database cannot be created: %v", err)
	}
	adminSQL, _ := admin.DB()
	defer func() {
		admin.Exec("DROP DATABASE IF EXISTS " + name)
		adminSQL.Close()
	}()

	db, err := gorm.Open(postgres.Open(dsn(name)), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		t.Fatal(err)
	}
	defer func() {
		if inner, _ := db.DB(); inner != nil {
			inner.Close()
		}
	}()
	if err := db.AutoMigrate(
		&domain.User{},
		&domain.TaskSpace{},
		&domain.ChatMessage{},
		&domain.DMConversation{},
		&domain.DMMessage{},
		&domain.DMRead{},
	); err != nil {
		t.Fatal(err)
	}

	ahora := time.Now()
	insertar := func(id, usuario, nombre string) {
		if err := db.Exec(`INSERT INTO users (id, username, name, email, password, created_at, updated_at)
			VALUES (?, ?, ?, ?, 'x', ?, ?)`, id, usuario, nombre, id+"@x.io", ahora, ahora).Error; err != nil {
			t.Fatal(err)
		}
	}
	insertar("u-con", "rvolkov", "Romanshk Volkov")
	// La razón del `NULLIF`: la columna existe desde antes que el hábito de
	// rellenarla, y `COALESCE` sobre `''` devuelve la cadena vacía en vez de
	// caer al usuario — o sea, un byline en blanco.
	insertar("u-sin", "jguzman", "")
	insertar("u-viewer", "ana", "Ana Ruiz")

	sp := &domain.TaskSpace{OrgID: "o1", Name: "Portento"}
	if err := db.Create(sp).Error; err != nil {
		t.Fatal(err)
	}

	t.Run("un mensaje de canal lo firma con su nombre", func(t *testing.T) {
		_, autor := NewChatRepository(db).Rotulos(sp.ID, "u-con")
		if autor != "Romanshk Volkov" {
			t.Fatalf("la campana diría %q", autor)
		}
	})

	t.Run("y un directo también", func(t *testing.T) {
		if got := NewDMRepository(db).NombreDe("u-con"); got != "Romanshk Volkov" {
			t.Fatalf("%q", got)
		}
	})

	t.Run("sin nombre puesto, cae al usuario en vez de quedarse en blanco", func(t *testing.T) {
		if got := NewDMRepository(db).NombreDe("u-sin"); got != "jguzman" {
			t.Fatalf("un byline vacío no dice quién escribió: %q", got)
		}
	})

	// Las tres superficies dicen lo mismo de la misma persona, que es el punto
	// entero de tener la expresión en un solo sitio.
	t.Run("la documentación dice lo mismo", func(t *testing.T) {
		if got := NewDocRepository(db).AuthorName("u-con"); got != "Romanshk Volkov" {
			t.Fatalf("%q", got)
		}
	})

	t.Run("channel messages and quotes carry display names with username fallback", func(t *testing.T) {
		chatRepo := NewChatRepository(db)
		first := &domain.ChatMessage{
			SpaceID:      sp.ID,
			OrgID:        sp.OrgID,
			AuthorUserID: "u-con",
			Kind:         domain.ChatKindUser,
			Body:         "Check https://example.test/runbook",
			CreatedAt:    ahora.Add(-2 * time.Minute),
		}
		first.ID = "chat-msg-named"
		if err := chatRepo.Create(first); err != nil {
			t.Fatal(err)
		}

		reply := &domain.ChatMessage{
			SpaceID:      sp.ID,
			OrgID:        sp.OrgID,
			AuthorUserID: "u-sin",
			Kind:         domain.ChatKindUser,
			Body:         "On it",
			ReplyToID:    &first.ID,
			CreatedAt:    ahora.Add(-time.Minute),
		}
		reply.ID = "chat-msg-fallback"
		if err := chatRepo.Create(reply); err != nil {
			t.Fatal(err)
		}

		msgs, err := chatRepo.List(sp.ID, "", time.Time{}, 10)
		if err != nil {
			t.Fatal(err)
		}
		if len(msgs) != 2 {
			t.Fatalf("expected 2 channel messages, got %d", len(msgs))
		}
		if msgs[0].AuthorName != "Romanshk Volkov" {
			t.Fatalf("expected display name on channel message, got %q", msgs[0].AuthorName)
		}
		if msgs[1].AuthorName != "jguzman" {
			t.Fatalf("expected username fallback when name is empty, got %q", msgs[1].AuthorName)
		}
		if msgs[1].ReplyTo == nil || msgs[1].ReplyTo.AuthorName != "Romanshk Volkov" {
			t.Fatalf("expected display name on quoted channel author, got %+v", msgs[1].ReplyTo)
		}

		links, err := chatRepo.LinksOf(sp.ID, "", time.Time{}, 10)
		if err != nil {
			t.Fatal(err)
		}
		if len(links.Items) != 1 || links.Items[0].AuthorName != "Romanshk Volkov" {
			t.Fatalf("expected display name on channel link citation, got %+v", links.Items)
		}

		latest, err := chatRepo.LatestBySpace([]string{sp.OrgID}, false)
		if err != nil {
			t.Fatal(err)
		}
		if len(latest) != 1 || latest[0].AuthorName != "jguzman" {
			t.Fatalf("expected username fallback on channel latest line, got %+v", latest)
		}
	})

	t.Run("direct messages and conversation summaries carry display names with username fallback", func(t *testing.T) {
		dmRepo := NewDMRepository(db)

		loNamed, hiNamed := domain.SortPair("u-viewer", "u-con")
		convNamed := &domain.DMConversation{OrgID: sp.OrgID, UserLoID: loNamed, UserHiID: hiNamed}
		convNamed.ID = "dm-conv-named"
		if err := db.Create(convNamed).Error; err != nil {
			t.Fatal(err)
		}

		loFallback, hiFallback := domain.SortPair("u-viewer", "u-sin")
		convFallback := &domain.DMConversation{OrgID: sp.OrgID, UserLoID: loFallback, UserHiID: hiFallback}
		convFallback.ID = "dm-conv-fallback"
		if err := db.Create(convFallback).Error; err != nil {
			t.Fatal(err)
		}

		first := &domain.DMMessage{
			ConversationID: convNamed.ID,
			OrgID:          sp.OrgID,
			AuthorUserID:   "u-con",
			Body:           "Hello",
			CreatedAt:      ahora.Add(-2 * time.Minute),
		}
		first.ID = "dm-msg-named"
		if err := dmRepo.Create(first); err != nil {
			t.Fatal(err)
		}

		reply := &domain.DMMessage{
			ConversationID: convNamed.ID,
			OrgID:          sp.OrgID,
			AuthorUserID:   "u-viewer",
			Body:           "Hi back",
			ReplyToID:      &first.ID,
			CreatedAt:      ahora.Add(-time.Minute),
		}
		reply.ID = "dm-msg-reply"
		if err := dmRepo.Create(reply); err != nil {
			t.Fatal(err)
		}

		fallbackMsg := &domain.DMMessage{
			ConversationID: convFallback.ID,
			OrgID:          sp.OrgID,
			AuthorUserID:   "u-sin",
			Body:           "Ping",
			CreatedAt:      ahora,
		}
		fallbackMsg.ID = "dm-msg-fallback"
		if err := dmRepo.Create(fallbackMsg); err != nil {
			t.Fatal(err)
		}

		namedThread, err := dmRepo.List(convNamed.ID, time.Time{}, 10)
		if err != nil {
			t.Fatal(err)
		}
		if len(namedThread) != 2 {
			t.Fatalf("expected 2 direct messages, got %d", len(namedThread))
		}
		if namedThread[0].AuthorName != "Romanshk Volkov" {
			t.Fatalf("expected display name on direct message, got %q", namedThread[0].AuthorName)
		}
		if namedThread[1].ReplyTo == nil || namedThread[1].ReplyTo.AuthorName != "Romanshk Volkov" {
			t.Fatalf("expected display name on quoted direct author, got %+v", namedThread[1].ReplyTo)
		}

		fallbackThread, err := dmRepo.List(convFallback.ID, time.Time{}, 10)
		if err != nil {
			t.Fatal(err)
		}
		if len(fallbackThread) != 1 || fallbackThread[0].AuthorName != "jguzman" {
			t.Fatalf("expected username fallback on direct message when name is empty, got %+v", fallbackThread)
		}

		summaries, err := dmRepo.Conversations("u-viewer", []string{sp.OrgID})
		if err != nil {
			t.Fatal(err)
		}
		if len(summaries) != 2 {
			t.Fatalf("expected 2 direct summaries, got %d", len(summaries))
		}
		byID := map[string]domain.DMSummary{}
		for _, s := range summaries {
			byID[s.ConversationID] = s
		}
		if got := byID[convNamed.ID]; got.Name != "Romanshk Volkov" || got.Username != "rvolkov" {
			t.Fatalf("expected Name=%q Username=%q, got Name=%q Username=%q", "Romanshk Volkov", "rvolkov", got.Name, got.Username)
		}
		if got := byID[convFallback.ID]; got.Name != "jguzman" || got.Username != "jguzman" {
			t.Fatalf("expected empty name to fall back to Username=%q, got Name=%q Username=%q", "jguzman", got.Name, got.Username)
		}
	})
}
