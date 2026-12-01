package service

import (
	"context"
	"errors"
	"fmt"
	"regexp"
	"strings"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

// La puerta de los miembros y de su agente a los puntos de una página
// (command-and-control-577, plan v2 P4). Quien llama ya comprobó que la
// persona es de la organización del documento; escribir, además, que no es
// lectora.

// ErrDocPointNotFound: el punto no está en el registro de la página.
var ErrDocPointNotFound = errors.New("doc-point-not-found")

// pointSHARe: lo que se acepta como sha de un commit (o una referencia corta
// de otro repo). Sin espacios: es un dato, no una nota.
var pointSHARe = regexp.MustCompile(`^[0-9A-Za-z._/-]{1,64}$`)

// MemberPage: la página del documento, viva.
func (s *DocShareService) memberPage(doc *domain.Doc, pageID string) (*domain.DocPage, error) {
	p, err := s.docs.FindPage(doc.ID, pageID)
	if err != nil {
		return nil, err
	}
	return p, nil
}

// MemberPoints: los puntos de una página con sus hilos.
//
//   - `since`: sólo los mensajes con `seq` mayor; los puntos van todos, porque
//     el estado y el consenso se calculan sobre el hilo entero.
//   - `pending`: sólo los puntos con mensajes de fuera después de su último
//     cambio de estado. Es lo que le queda por mirar a quien llega mañana.
//   - `share`: sólo los mensajes de ese enlace y los del equipo.
func (s *DocShareService) MemberPoints(doc *domain.Doc, pageID string, since int64, pending bool, share string) (*domain.MemberPoints, error) {
	p, err := s.memberPage(doc, pageID)
	if err != nil {
		return nil, err
	}
	return s.memberPoints(doc, p, since, pending, share)
}

func (s *DocShareService) memberPoints(doc *domain.Doc, p *domain.DocPage, since int64, pending bool, share string) (*domain.MemberPoints, error) {
	pts, err := s.points.Points([]string{p.ID})
	if err != nil {
		return nil, err
	}
	var filter *string
	if share != "" {
		filter = &share
	}
	msgs, err := s.points.Messages(doc.ID, []string{p.ID}, 0, filter)
	if err != nil {
		return nil, err
	}
	audiences, err := s.points.Audiences(doc.ID)
	if err != nil {
		return nil, err
	}
	cursor, err := s.points.Cursor(doc.ID)
	if err != nil {
		return nil, err
	}
	byPoint := map[string][]domain.DocPointMessage{}
	for _, m := range msgs {
		byPoint[m.PointID] = append(byPoint[m.PointID], m)
	}
	out := &domain.MemberPoints{Points: []domain.MemberPoint{}, General: []domain.MemberPointMessage{}, Cursor: cursor}
	for _, m := range byPoint[""] {
		if m.Seq > since {
			out.General = append(out.General, memberMessage(m, audiences, ""))
		}
	}
	for _, pt := range pts {
		thread := byPoint[pt.PointID]
		var lastStatus, lastOutside int64
		stale := false
		for _, m := range thread {
			if m.Kind == domain.PointMsgStatus {
				lastStatus = m.Seq
			}
			if m.Outside() {
				lastOutside = m.Seq
				if m.PointHash != "" && m.PointHash != pt.Hash {
					stale = true
				}
			}
		}
		isPending := lastOutside > lastStatus
		if pending && !isPending {
			continue
		}
		if pt.RetiredAt != nil && len(thread) == 0 {
			continue
		}
		opts := pt.Options
		if opts == nil {
			opts = []string{}
		}
		mp := domain.MemberPoint{
			ID: pt.PointID, Kind: pt.Kind, Options: opts, Text: pt.Text, Target: pt.Target,
			Status: pt.Status, StatusNote: pt.StatusNote, AppliedSHA: pt.AppliedSHA, StatusAt: pt.StatusAt,
			Retired: pt.RetiredAt != nil, Stale: stale, Pending: isPending,
			Consensus: domain.Consensus(pt.Kind, thread), Messages: []domain.MemberPointMessage{},
		}
		for _, m := range thread {
			if m.Seq > since {
				mp.Messages = append(mp.Messages, memberMessage(m, audiences, pt.Hash))
			}
		}
		out.Points = append(out.Points, mp)
	}
	return out, nil
}

func memberMessage(m domain.DocPointMessage, audiences map[string]string, currentPointHash string) domain.MemberPointMessage {
	out := domain.MemberPointMessage{
		ID: m.ID, Seq: m.Seq, Kind: m.Kind,
		Author: domain.PointAuthor{
			Name: m.NameAtTime, External: m.Outside(), Verified: !m.Outside(), ViaAgent: m.ViaAgent,
		},
		Verdict: m.Verdict, Choice: m.Choice, AmendedText: m.AmendedText, Body: m.Body, Status: m.Status,
		BaseHashStale: m.BaseStale,
		Stale:         m.Outside() && currentPointHash != "" && m.PointHash != "" && m.PointHash != currentPointHash,
		CreatedAt:     m.CreatedAt,
	}
	if m.ShareID != nil {
		out.Author.Audience = audiences[*m.ShareID]
	}
	if files := domain.PointAttachments(m, func(n int) string {
		return fmt.Sprintf("/api/v1/doc-point-messages/%s/attachments/%d", m.ID, n)
	}); len(files) > 0 {
		out.Attachments = files
		out.Attachment = &files[0]
	}
	return out
}

// registryPoint: un punto del registro de la página, vivo o retirado.
func (s *DocShareService) registryPoint(pageID, pointID string) (*domain.DocPagePoint, error) {
	pt, err := s.points.Point(pageID, pointID)
	if errors.Is(err, repository.ErrDocPointNotFound) {
		return nil, &domain.PointError{Code: domain.PointErrUnknown, Reason: "this page has no point " + pointID}
	}
	return pt, err
}

// MemberAuthor: quien escribe desde dentro. `ViaAgent` si llega con un token.
type MemberAuthor struct {
	UserID   string
	ViaAgent bool
}

// Reply: un miembro (o su agente) contesta dentro de un punto, o a la página
// con `pointID` vacío. **El equipo propone, no vota**: sólo texto y, si
// acaso, un adjunto. Lo ven todos los enlaces de la página.
func (s *DocShareService) Reply(doc *domain.Doc, pageID, pointID string, who MemberAuthor, body string, uploads ...Uploader) (*domain.MemberPointMessage, error) {
	uploads = nonNilUploads(uploads)
	p, err := s.memberPage(doc, pageID)
	if err != nil {
		return nil, err
	}
	var pt *domain.DocPagePoint
	if pointID != "" {
		if pt, err = s.registryPoint(p.ID, pointID); err != nil {
			return nil, err
		}
	}
	text := domain.CleanText(body)
	if text == "" && len(uploads) == 0 {
		return nil, &domain.PointError{Code: domain.PointErrEmpty, Reason: "the reply is empty"}
	}
	if len([]rune(text)) > domain.MaxPointMsgBody {
		return nil, &domain.PointError{Code: domain.PointErrTooLong, Reason: "the reply is longer than 4000 characters"}
	}
	msg := &domain.DocPointMessage{
		OrgID: doc.OrgID, DocID: doc.ID, PageID: p.ID, PointID: pointID,
		AuthorUserID: &who.UserID, ViaAgent: who.ViaAgent, NameAtTime: s.docs.AuthorName(who.UserID),
		BaseHash: p.BodyHash, CreatedAt: s.now(),
	}
	if text != "" {
		msg.Body = &text
	}
	if pt != nil {
		msg.PointHash = pt.Hash
	}
	if len(uploads) > domain.MaxAnswerFiles {
		return nil, &domain.PointError{Code: "too-many-files", Reason: "a reply takes up to 8 files"}
	}
	stored, err := uploadAll(doc.ID, uploads)
	if err != nil {
		return nil, err
	}
	msg.Files = messageFiles(stored)
	if err := s.points.AddMessage(msg, nil); err != nil {
		discardAll(stored)
		return nil, err
	}
	s.publishPointEvent(msg)
	hash := ""
	if pt != nil {
		hash = pt.Hash
	}
	out := memberMessage(*msg, nil, hash)
	return &out, nil
}

// SetPoint cambia el estado, la nota, el sha o el destino de un punto. Un
// cambio de estado deja su línea en el hilo, que avanza el cursor: quien
// respondió ve «aplicado» en su siguiente sondeo.
func (s *DocShareService) SetPoint(doc *domain.Doc, pageID, pointID string, who MemberAuthor, req domain.SetPointRequest) (*domain.MemberPoint, error) {
	p, err := s.memberPage(doc, pageID)
	if err != nil {
		return nil, err
	}
	pt, err := s.registryPoint(p.ID, pointID)
	if err != nil {
		return nil, err
	}
	if req.Status == nil && req.Target == nil {
		return nil, &domain.PointError{Code: domain.PointErrEmpty, Reason: "say a status or a target"}
	}
	if req.Status == nil && (req.Note != nil || req.SHA != nil) {
		return nil, &domain.PointError{Code: domain.PointErrFieldNotAllowed, Reason: "a note or a sha goes with a status"}
	}
	var status, note, sha string
	if req.Status != nil {
		status = *req.Status
		if !domain.ValidPointStatus(status) {
			return nil, &domain.PointError{Code: domain.PointErrBadStatus, Reason: "a point is open, applied or discarded"}
		}
		if req.Note != nil {
			note = domain.CleanName(*req.Note)
		}
		if len([]rune(note)) > domain.MaxPointNote {
			return nil, &domain.PointError{Code: domain.PointErrTooLong, Reason: "the note is longer than 500 characters"}
		}
		if req.SHA != nil {
			sha = strings.TrimSpace(*req.SHA)
		}
		if sha != "" && (status != domain.PointApplied || !pointSHARe.MatchString(sha)) {
			return nil, &domain.PointError{Code: domain.PointErrFieldNotAllowed,
				Reason: "a sha goes only with applied, and is up to 64 letters, digits and ._/-"}
		}
	}
	if req.Target != nil {
		target := domain.CleanName(*req.Target)
		if len([]rune(target)) > domain.MaxPointTarget {
			return nil, &domain.PointError{Code: domain.PointErrTooLong, Reason: "the target is longer than 500 characters"}
		}
		if err := s.points.SetTarget(p.ID, pointID, target); err != nil {
			return nil, err
		}
	}
	if req.Status != nil {
		msg, err := s.points.SetStatus(pt, doc.OrgID, status, note, sha, who.UserID, s.docs.AuthorName(who.UserID), who.ViaAgent)
		if err != nil {
			return nil, err
		}
		s.publishPointEvent(msg)
	}
	all, err := s.memberPoints(doc, p, 0, false, "")
	if err != nil {
		return nil, err
	}
	for i := range all.Points {
		if all.Points[i].ID == pointID {
			return &all.Points[i], nil
		}
	}
	return nil, ErrDocPointNotFound
}

// WaitPoints espera a que llegue algo a la página con `seq > since`, como
// RequestService.Wait: suscrito al hub **antes** de mirar la base, así que lo
// que llegue entre las dos cosas no se pierde. Si ya hay algo nuevo, vuelve
// en el acto.
func (s *DocShareService) WaitPoints(ctx context.Context, doc *domain.Doc, pageID, viewerID string, since int64, timeout time.Duration) (*domain.PointWait, error) {
	p, err := s.memberPage(doc, pageID)
	if err != nil {
		return nil, err
	}
	if timeout <= 0 || timeout > s.waitCap {
		timeout = s.waitCap
	}
	var ch <-chan events.Event
	if s.hub != nil {
		var stop func()
		ch, stop = s.hub.Subscribe(viewerID, []string{doc.OrgID})
		defer stop()
	}
	check := func() (*domain.PointWait, error) {
		mp, err := s.memberPoints(doc, p, since, false, "")
		if err != nil {
			return nil, err
		}
		fresh := len(mp.General) > 0
		for _, pt := range mp.Points {
			if len(pt.Messages) > 0 {
				fresh = true
			}
		}
		return &domain.PointWait{New: fresh, Points: mp}, nil
	}
	if w, err := check(); err != nil || w.New {
		return w, err
	}
	if s.waitChecked != nil {
		s.waitChecked()
	}
	timer := time.NewTimer(timeout)
	defer timer.Stop()
	for {
		if s.afterCheck != nil {
			s.afterCheck()
		}
		select {
		case <-ctx.Done():
			return check()
		case <-timer.C:
			return check()
		case ev, ok := <-ch:
			if !ok {
				return check()
			}
			if ev.Type == DocPointEvent && eventField(ev.Data, "pageId") == p.ID {
				return check()
			}
		}
	}
}

// publishPointEvent: el hilo de una página creció. A los miembros de la
// organización (la página abierta en la app nativa) y a quien espera en
// WaitPoints. Sólo ids y el número: el texto se pide con permiso.
func (s *DocShareService) publishPointEvent(m *domain.DocPointMessage) {
	if s.hub == nil {
		return
	}
	s.hub.Publish(events.Event{Type: DocPointEvent, OrgID: m.OrgID, Data: map[string]any{
		"docId": m.DocID, "pageId": m.PageID, "point": m.PointID, "seq": m.Seq,
	}})
}

// MemberMessageAttachment: el mensaje de un adjunto, para un miembro de su
// organización (lo comprueba quien llama con `OrgID`).
func (s *DocShareService) MemberMessageAttachment(messageID string, n int) (*domain.DocPointMessage, *domain.DocPointMessageFile, error) {
	m, err := s.points.Message(messageID)
	if err != nil {
		return nil, nil, ErrDocPointNotFound
	}
	files := m.AttachedFiles()
	if n < 0 || n >= len(files) {
		return nil, nil, ErrDocPointNotFound
	}
	return m, &files[n], nil
}
