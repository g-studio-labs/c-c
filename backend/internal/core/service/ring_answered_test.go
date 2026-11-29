package service

import (
	"testing"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
)

// Entrar a una reunión contesta el timbre a ella: se lo dice a quien llamaba y
// a todos tus dispositivos (command-and-control-588).
//
// Roturas que atrapa: no avisar al dar la entrada (el otro escritorio suena
// los 20 s, y quien llama acaba en «no contestó»); avisar sin la reunión
// (callaría el timbre del canal del que cuelga y no el suyo); avisar a la
// organización entera; no avisar a quien llamaba.
func TestJoiningAMeetingAnswersTheRing(t *testing.T) {
	svc, _, _ := callsUnderTest(t, &fakeSFU{})
	hub := events.NewHub()
	svc.WithHub(hub)
	mine, _ := hub.Subscribe("u-host", []string{"org-1"})
	others, _ := hub.Subscribe("u-other", []string{"org-1"})
	inv := newInvite(t, svc, strp("esp-1"), 0)
	if err := svc.repo.DB().AutoMigrate(&domain.OpenRing{}); err != nil {
		t.Fatal(err)
	}
	// Quien llama no necesita ser de la organización aquí: el timbre se
	// apunta directamente como lo apunta Ring.
	if err := svc.rings.Ring(inv.Room(), "u-host", "u-caller", svc.now(), svc.now().Add(TimbreTTL)); err != nil {
		t.Fatal(err)
	}
	caller, _ := hub.Subscribe("u-caller", []string{"org-1"})

	if _, err := svc.MemberToken(inv, "u-host", "host"); err != nil {
		t.Fatal(err)
	}
	var got *events.Event
	select {
	case e := <-mine:
		got = &e
	case <-time.After(time.Second):
	}
	if got == nil || got.Type != "voice.ring.answered" {
		t.Fatalf("entrar a la reunión no avisó a tus dispositivos: %+v", got)
	}
	answered, ok := got.Data.(*domain.VoiceRingAnswered)
	if !ok || answered.InviteID == nil || *answered.InviteID != inv.ID || answered.SpaceID != "esp-1" || answered.UserID != "u-host" {
		t.Fatalf("el aviso tiene que decir a qué reunión entraste y quién: %+v", got.Data)
	}
	select {
	case e := <-caller:
		if e.Type != "voice.ring.answered" || e.Data != got.Data {
			t.Fatalf("a quien llamaba le llegó otra cosa: %+v", e)
		}
	case <-time.After(time.Second):
		t.Fatal("quien llamaba no se enteró de que contestó")
	}
	select {
	case e := <-others:
		t.Fatalf("le llegó a otra persona de la organización: %s", e.Type)
	default:
	}
}
