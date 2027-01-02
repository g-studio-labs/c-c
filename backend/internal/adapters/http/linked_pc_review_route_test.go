package http

import (
	"fmt"
	"sync"
	"testing"
	"time"

	"gorm.io/gorm"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/repository"
	"github.com/guz-studio/cac/backend/internal/core/service"
)

// interleave corre `first` hasta que ha leído de `table`, la para ahí, corre
// `second`, y suelta a la primera cuando la segunda terminó o está esperando un
// bloqueo. El cruce sale siempre igual, sin depender de cuánto tarda nada.
func (f *pcFixture) interleave(t *testing.T, table string, first, second func()) {
	t.Helper()
	f.interleaveWhen(t, func(db *gorm.DB) bool { return db.Statement.Table == table }, table, first, second)
}

// interleaveWhen is interleave stopping at the first query `stop` picks.
func (f *pcFixture) interleaveWhen(t *testing.T, stop func(*gorm.DB) bool, table string, first, second func()) {
	t.Helper()
	read, resume := make(chan struct{}), make(chan struct{})
	var once sync.Once
	name := "test:interleave"
	if err := f.db.Callback().Query().After("gorm:query").Register(name, func(db *gorm.DB) {
		if !stop(db) {
			return
		}
		held := false
		once.Do(func() { held = true })
		if held {
			close(read)
			<-resume
		}
	}); err != nil {
		t.Fatal(err)
	}
	defer f.db.Callback().Query().Remove(name)

	firstDone, secondDone := make(chan struct{}), make(chan struct{})
	go func() { defer close(firstDone); first() }()
	select {
	case <-read:
	case <-firstDone:
		t.Fatalf("the first request never read %s", table)
	}
	go func() { defer close(secondDone); second() }()
	for waiting := false; !waiting; {
		select {
		case <-secondDone:
			waiting = true
		default:
			var blocked int
			f.db.Raw(`SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() AND wait_event_type = 'Lock'`).Scan(&blocked)
			waiting = blocked > 0
			time.Sleep(5 * time.Millisecond)
		}
	}
	close(resume)
	<-firstDone
	<-secondDone
}

// confirmed deja un QR reclamado y con el sí del escritorio.
func (f *pcFixture) confirmed(t *testing.T, pc testPC) (testLink, string) {
	t.Helper()
	l := f.link(t, pc)
	if status, _ := f.claim(l.code); status != 200 {
		t.Fatalf("claim: %d", status)
	}
	path := "/api/v1/linked-pc/" + pc.id + "/links/" + l.id
	f.must(t, 200, "POST", path+"/confirm", f.ana, "", nil)
	return l, path
}

// phone entra por un QR y devuelve su refresh.
func (f *pcFixture) phone(t *testing.T, pc testPC) string {
	t.Helper()
	l, _ := f.confirmed(t, pc)
	status, session := f.exchange(l.code, testVerifier)
	if status != 200 {
		t.Fatalf("exchange: %d", status)
	}
	return str(session, "refreshToken")
}

func (f *pcFixture) agent(pc testPC) int {
	code, _, _ := f.call("GET", "/api/v1/linked-pc-agent/me", pc.token, "", nil)
	return code
}

func TestChangingThePasswordCutsTheComputerAndItsPhones(t *testing.T) {
	for name, cut := range map[string]func(*testing.T, *pcFixture){
		"change": func(t *testing.T, f *pcFixture) {
			hash, err := repository.HashPassword("la-de-antes-1")
			if err != nil {
				t.Fatal(err)
			}
			f.db.Exec(`UPDATE users SET password = ? WHERE id = 'u-ana'`, hash)
			f.must(t, 200, "POST", "/api/v1/auth/change-password", f.ana, "",
				map[string]any{"currentPassword": "la-de-antes-1", "newPassword": "la-de-despues-2"})
		},
		// El restablecimiento por correo entra por aquí.
		"reset": func(t *testing.T, f *pcFixture) {
			if err := service.NewAuthService(repository.NewAuthRepository(f.db)).RevokeSessions("u-ana"); err != nil {
				t.Fatal(err)
			}
		},
	} {
		t.Run(name, func(t *testing.T) {
			f := pcSetup(t)
			pc := f.connect(t)
			s := f.listen(t, pc, "s-1", "web", "")
			refresh := f.phone(t, pc)
			pending, _ := f.confirmed(t, pc)

			cut(t, f)

			if got := f.agent(pc); got != 401 {
				t.Fatalf("the computer still gets in: %d", got)
			}
			if code, _, _ := f.call("GET", "/api/v1/linked-pc-agent/sessions/"+s.id+"/next", pc.token, s.key, nil); code != 401 {
				t.Fatalf("its session still reads: %d", code)
			}
			if got := f.refresh(refresh); got != 401 {
				t.Fatalf("the phone is still signed in: %d", got)
			}
			if status, _ := f.exchange(pending.code, testVerifier); status == 200 {
				t.Fatal("a QR accepted before the change still signs a phone in")
			}
		})
	}
}

func TestDisconnectingTheComputerSignsItsPhonesOut(t *testing.T) {
	f := pcSetup(t)
	pc := f.connect(t)
	refresh := f.phone(t, pc)
	pending, _ := f.confirmed(t, pc)

	f.must(t, 200, "DELETE", "/api/v1/linked-pc/"+pc.id, f.ana, "", nil)

	if got := f.refresh(refresh); got != 401 {
		t.Fatalf("the phone of a disconnected computer is still signed in: %d", got)
	}
	// Volver a conectar no le devuelve la entrada a nadie.
	again := f.connect(t)
	if status, _ := f.exchange(pending.code, testVerifier); status == 200 {
		t.Fatal("an old QR came back to life with the computer")
	}
	if phones := f.must(t, 200, "GET", "/api/v1/linked-pc/"+again.id+"/phones", f.ana, "", nil); phones["list"] != nil {
		t.Fatalf("phones after reconnecting: %v", phones)
	}
}

func TestSayingNoAlwaysWinsOverTheExchange(t *testing.T) {
	f := pcSetup(t)
	pc := f.connect(t)
	l, path := f.confirmed(t, pc)

	var rejected, exchanged int
	var session map[string]any
	f.interleave(t, "pc_links",
		func() { rejected, _, _ = f.call("POST", path+"/reject", f.ana, "", nil) },
		func() { exchanged, session = f.exchange(l.code, testVerifier) })

	if rejected != 200 {
		t.Fatalf("reject: %d", rejected)
	}
	if exchanged == 200 {
		if got := f.refresh(str(session, "refreshToken")); got != 401 {
			t.Fatalf("the desktop said no and the phone is in: %d", got)
		}
	}
	if shown := f.must(t, 200, "GET", path, f.ana, "", nil); str(shown, "status") != domain.PCLinkRejected {
		t.Fatalf("the desktop sees %v", shown)
	}

	// Y sin cruce: decir que no después de que entró también lo saca.
	late, latePath := f.confirmed(t, pc)
	_, in := f.exchange(late.code, testVerifier)
	f.must(t, 200, "POST", latePath+"/reject", f.ana, "", nil)
	if got := f.refresh(str(in, "refreshToken")); got != 401 {
		t.Fatalf("rejected after entering and still in: %d", got)
	}
}

func TestConfirmingTwiceGivesOneSession(t *testing.T) {
	f := pcSetup(t)
	pc := f.connect(t)
	l, path := f.confirmed(t, pc)

	var first int
	f.interleave(t, "pc_links",
		func() { f.call("POST", path+"/confirm", f.ana, "", nil) },
		func() { first, _ = f.exchange(l.code, testVerifier) })
	second, _ := f.exchange(l.code, testVerifier)

	if first != 200 || second == 200 {
		t.Fatalf("exchanges: %d then %d, want one session", first, second)
	}
}

func TestOneMessageNeverReachesTwoSessions(t *testing.T) {
	f := pcSetup(t)
	pc := f.connect(t)
	a := f.listen(t, pc, "s-a", "web", "")
	msg := f.say(t, pc, "revisa el inicio")
	b := f.listen(t, pc, "s-b", "api", "")
	// A sigue viva y deja vencer el plazo: a B le toca.
	for range 4 {
		f.advance(30 * time.Second)
		f.db.Exec(`UPDATE pc_sessions SET last_seen_at = ?`, f.clock())
	}

	var took int
	var inbox []string
	f.interleave(t, "pc_messages",
		func() { took = f.take(pc, a, msg) },
		func() { inbox = f.next(t, pc, b) })

	if took == 200 && len(inbox) != 0 {
		t.Fatalf("a took it and b was also given it: %v", inbox)
	}
	if took != 200 && len(inbox) != 1 {
		t.Fatalf("nobody has it: take %d, inbox %v", took, inbox)
	}
}

func TestOneCodeIsClaimedOnceAndExchangedOnce(t *testing.T) {
	f := pcSetup(t)
	pc := f.connect(t)

	l := f.link(t, pc)
	var one, two int
	f.interleave(t, "pc_links",
		func() { one, _ = f.claim(l.code) },
		func() { two, _ = f.claim(l.code) })
	if (one == 200) == (two == 200) {
		t.Fatalf("two phones claiming at once: %d and %d", one, two)
	}

	c, _ := f.confirmed(t, pc)
	f.interleave(t, "pc_links",
		func() { one, _ = f.exchange(c.code, testVerifier) },
		func() { two, _ = f.exchange(c.code, testVerifier) })
	if (one == 200) == (two == 200) {
		t.Fatalf("two exchanges at once: %d and %d", one, two)
	}
}

func TestAnUntakenMessageComesBackWithItsSession(t *testing.T) {
	f := pcSetup(t)
	pc := f.connect(t)
	a := f.listen(t, pc, "s-a", "web", "")
	msg := f.say(t, pc, "revisa el inicio")

	// Se duerme el portátil: deja de preguntar más de lo que dura viva.
	f.advance(domain.PCSessionLive + time.Second)
	if m := f.message(t, pc, msg); str(m, "state") != domain.PCStatePending {
		t.Fatalf("with nobody listening: %v", m)
	}
	if got := f.next(t, pc, a); len(got) != 1 {
		t.Fatalf("the only session came back and was not given it: %v (%v)", got, f.message(t, pc, msg))
	}
}

func TestTheQRIsNoGoodForADisconnectedComputerOrOutOfTime(t *testing.T) {
	f := pcSetup(t)
	pc := f.connect(t)

	late := f.link(t, pc)
	f.claim(late.code)
	f.advance(domain.PCLinkTTL + time.Second)
	f.must(t, 410, "POST", "/api/v1/linked-pc/"+pc.id+"/links/"+late.id+"/confirm", f.ana, "", nil)

	// Sólo la PC marcada, con el QR intacto: la puerta también mira la PC.
	orphan := f.link(t, pc)
	f.db.Exec(`UPDATE linked_pcs SET revoked_at = now() WHERE id = ?`, pc.id)
	if status, _ := f.claim(orphan.code); status != 404 {
		t.Fatalf("the QR of a disconnected computer was claimed: %d", status)
	}
}

func TestGuessingCodesIsLimited(t *testing.T) {
	f := pcSetup(t)
	for path, max := range map[string]int{"claim": 30, "token": 200} {
		var status int
		for i := 0; i <= max; i++ {
			status, _, _ = f.call("POST", "/api/v1/auth/pc-link/"+path, "", "", map[string]any{
				"code": fmt.Sprintf("inventado-%d", i), "codeChallenge": domain.PKCEChallengeS256(testVerifier),
				"codeVerifier": testVerifier, "deviceName": "x", "deviceOs": "android"})
			if i < max && status == 429 {
				t.Fatalf("%s: limited at attempt %d of %d", path, i+1, max)
			}
		}
		if status != 429 {
			t.Fatalf("%s: attempt %d answered %d, want 429", path, max+1, status)
		}
	}
}
