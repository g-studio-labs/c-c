package service

import (
	"encoding/json"
	"errors"
	"time"

	"github.com/google/uuid"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	lg "github.com/guz-studio/cac/backend/internal/core/logger"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// BriefService arma y sirve el brief de la mañana (command-and-control-601).
//
// Corre en todas las réplicas a la vez y no se coordinan: cada una arma, y la
// base decide quién gana (índice único y `ON CONFLICT DO NOTHING`). Sólo quien
// insertó apunta el evento en el diario, así que el evento siempre nombra la
// fila que quedó.
type BriefService struct {
	repo    *repository.BriefRepository
	journal *EventJournal
	now     func() time.Time
	// beforeInsert y beforePublish: puntos donde una prueba retiene un armado
	// (una Gate) para cruzar dos réplicas sin cronometrar nada. Nil fuera de
	// las pruebas.
	beforeInsert  func(userID string)
	beforePublish func(userID string)
	beforeTick    func() error
}

func NewBriefService(repo *repository.BriefRepository, journal *EventJournal) *BriefService {
	return &BriefService{repo: repo, journal: journal, now: time.Now}
}

// WithBeforeTick registers a morning pre-pass (e.g. Basecamp catch-up) run before briefs are built.
func (s *BriefService) WithBeforeTick(fn func() error) *BriefService {
	s.beforeTick = fn
	return s
}

// WithClock: el reloj, para las pruebas.
func (s *BriefService) WithClock(now func() time.Time) *BriefService {
	s.now = now
	return s
}

// BriefTick es una pasada del armador. Devuelve cuántos briefs insertó esta
// réplica.
func (s *BriefService) BriefTick() (int, error) {
	if s.beforeTick != nil {
		if err := s.beforeTick(); err != nil {
			lg.Warn("brief pre-tick failed: " + err.Error())
		}
	}
	now := s.now()
	people, err := s.repo.Candidates()
	if err != nil {
		return 0, err
	}
	built := 0
	var firstErr error
	for _, p := range people {
		ok, err := s.buildFor(p, now)
		if err != nil {
			lg.Error("brief: " + p.UserID + ": " + err.Error())
			if firstErr == nil {
				firstErr = err
			}
			continue
		}
		if ok {
			built++
		}
	}
	return built, firstErr
}

func (s *BriefService) buildFor(p repository.BriefCandidate, now time.Time) (bool, error) {
	loc := domain.BriefLocation(p.Timezone)
	day, due := domain.BriefDue(now, loc)
	if !due {
		return false, nil
	}
	existing, err := s.repo.Find(p.UserID, day, domain.DayBriefKindBrief)
	if err != nil {
		return false, err
	}
	if existing != nil {
		// La fila quedó pero su evento no (la réplica que insertó cayó, o el
		// diario falló justo después): se vuelve a publicar con la fila que
		// quedó. Append es idempotente por clave, así que dos réplicas que
		// lo intenten a la vez dejan uno.
		return false, s.republish(existing)
	}
	in, err := s.repo.InputsForDay(p.UserID, p.OrgIDs, day)
	if err != nil {
		return false, err
	}
	sections := domain.BuildBrief(in, day, loc)
	raw, err := json.Marshal(sections)
	if err != nil {
		return false, err
	}
	if s.beforeInsert != nil {
		s.beforeInsert(p.UserID)
	}
	row := &domain.DayBrief{ID: uuid.NewString(), UserID: p.UserID, Day: day, Kind: domain.DayBriefKindBrief,
		Sections: raw, BuiltAt: now}
	inserted, err := s.repo.Insert(row)
	if err != nil || !inserted {
		return false, err
	}
	if s.beforePublish != nil {
		s.beforePublish(p.UserID)
	}
	return true, s.publish(row, sections)
}

func (s *BriefService) publish(row *domain.DayBrief, sections domain.BriefSections) error {
	if s.journal == nil {
		return nil
	}
	_, _, err := s.journal.Append(domain.UserEventInput{
		UserID: row.UserID, Type: domain.UserEventBriefReady, Key: BriefEventKey(row.UserID, row.Day), Mine: true,
		Data: map[string]any{"id": row.ID, "day": domain.DayString(row.Day), "counts": sections.Counts()},
	})
	return err
}

// republish publica el evento de una fila que ya existe, si falta.
func (s *BriefService) republish(row *domain.DayBrief) error {
	if s.journal == nil {
		return nil
	}
	has, err := s.repo.HasEvent(row.UserID, BriefEventKey(row.UserID, row.Day))
	if err != nil || has {
		return err
	}
	var sections domain.BriefSections
	if err := json.Unmarshal(row.Sections, &sections); err != nil {
		return err
	}
	return s.publish(row, sections)
}

// BriefEventKey: la clave del evento en el diario, una por persona y día.
func BriefEventKey(userID string, day time.Time) string {
	return "brief:" + userID + ":" + domain.DayString(day)
}

// StartBriefs: el reloj del armador, cada cinco minutos.
func (s *BriefService) StartBriefs() {
	go func() {
		tick := time.NewTicker(5 * time.Minute)
		defer tick.Stop()
		for {
			if _, err := s.BriefTick(); err != nil {
				lg.Error("brief tick failed: " + err.Error())
			}
			<-tick.C
		}
	}()
}

// ErrBadBriefDay: `?day=` no es YYYY-MM-DD.
var ErrBadBriefDay = errors.New("day must be YYYY-MM-DD")

// briefDay: el día pedido, o el de hoy en la zona de la persona.
func (s *BriefService) briefDay(userID, day string) (time.Time, error) {
	if day != "" {
		d, err := time.Parse("2006-01-02", day)
		if err != nil {
			return time.Time{}, ErrBadBriefDay
		}
		return d, nil
	}
	tz, err := s.repo.Timezone(userID)
	if err != nil {
		return time.Time{}, err
	}
	return domain.DayOf(s.now(), domain.BriefLocation(tz)), nil
}

// Get: el brief de `userID` de ese día ("" = hoy en su zona), tal como lo
// puede leer hoy con sus membresías (`orgs`). Nil si no hay. `userID` es
// siempre quien pregunta: no hay forma de pedir el de otro.
func (s *BriefService) Get(userID, day string, orgs map[string]bool) (*domain.BriefView, error) {
	d, err := s.briefDay(userID, day)
	if err != nil {
		return nil, err
	}
	row, err := s.repo.Find(userID, d, domain.DayBriefKindBrief)
	if err != nil || row == nil {
		return nil, err
	}
	var sections domain.BriefSections
	if err := json.Unmarshal(row.Sections, &sections); err != nil {
		return nil, err
	}
	visible := sections.VisibleTo(orgs)
	return &domain.BriefView{ID: row.ID, Day: domain.DayString(row.Day), BuiltAt: row.BuiltAt, SeenAt: row.SeenAt,
		Counts: visible.Counts(), Sections: visible.Capped()}, nil
}

// Seen marca visto el brief de ese día de quien pregunta. `false` si no había
// o ya estaba visto.
func (s *BriefService) Seen(userID, day string) (bool, error) {
	d, err := s.briefDay(userID, day)
	if err != nil {
		return false, err
	}
	return s.repo.MarkSeen(userID, d, domain.DayBriefKindBrief, s.now())
}

// TodayUnseen: las cuentas del brief de hoy, si no se ha visto. Es lo que
// lleva /context?only=inProgress para el hook de arranque.
func (s *BriefService) TodayUnseen(userID string, orgs map[string]bool) *domain.BriefSummary {
	v, err := s.Get(userID, "", orgs)
	if err != nil || v == nil || v.SeenAt != nil {
		return nil
	}
	return &domain.BriefSummary{ID: v.ID, Day: v.Day, Counts: v.Counts}
}
