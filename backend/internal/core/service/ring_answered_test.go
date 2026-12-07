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

// Rechazar el timbre de una reunión calla los demás dispositivos de quien
// rechaza y le dice a quien llamaba (command-and-control-435).
//
// Roturas que atrapa: no avisar a los dispositivos de quien rechaza; avisar sin
// la reunión; no avisar a quien llamaba; dejar el timbre abierto.
func TestDecliningAMeetingRingSilencesTheCalleesDevices(t *testing.T) {
	svc, _, _ := callsUnderTest(t, &fakeSFU{})
	hub := events.NewHub()
	svc.WithHub(hub)
	inv := newInvite(t, svc, strp("esp-1"), 0)
	if err := svc.repo.DB().AutoMigrate(&domain.OpenRing{}); err != nil {
		t.Fatal(err)
	}
	if err := svc.repo.DB().AutoMigrate(&domain.OrgMembership{}); err != nil {
		t.Fatal(err)
	}
	if err := svc.repo.DB().Create(&domain.OrgMembership{OrgID: "org-1", UserID: "u-caller", Role: domain.OrgRoleMember}).Error; err != nil {
		t.Fatal(err)
	}
	if err := svc.rings.Ring(inv.Room(), "u-host", "u-caller", svc.now(), svc.now().Add(TimbreTTL)); err != nil {
		t.Fatal(err)
	}
	mine, _ := hub.Subscribe("u-host", []string{"org-1"})
	caller, _ := hub.Subscribe("u-caller", []string{"org-1"})

	if err := svc.DeclineRing(inv, "u-host", "u-caller"); err != nil {
		t.Fatal(err)
	}
	select {
	case e := <-mine:
		d, ok := e.Data.(*domain.VoiceRingDeclined)
		if e.Type != "voice.ring.declined" || !ok || d.InviteID == nil || *d.InviteID != inv.ID || d.From != "u-caller" {
			t.Fatalf("el aviso a tus dispositivos está mal: %s %+v", e.Type, e.Data)
		}
	case <-time.After(time.Second):
		t.Fatal("tus otros dispositivos no se enteraron")
	}
	select {
	case e := <-caller:
		if c, ok := e.Data.(*domain.VoiceRingCancel); e.Type != "voice.ring.cancel" || !ok || c.From != "u-host" {
			t.Fatalf("a quien llamaba le llegó otra cosa: %s %+v", e.Type, e.Data)
		}
	case <-time.After(time.Second):
		t.Fatal("quien llamaba no se enteró")
	}
	left, err := svc.rings.Answered(inv.Room(), "u-host", svc.now())
	if err != nil || len(left) != 0 {
		t.Fatalf("el timbre rechazado seguía abierto: %v %v", left, err)
	}
}
