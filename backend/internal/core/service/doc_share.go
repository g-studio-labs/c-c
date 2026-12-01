package service

import (
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"regexp"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	"github.com/guz-studio/cac/backend/internal/core/events"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

var (
	// ErrDocShareTTL: la duración no es 1, 7 ni 30 días.
	ErrDocShareTTL = errors.New("doc-share-bad-ttl")
	// ErrDocShareInvalid: el enlace no abre nada. Firma mala, caducado,
	// revocado, página borrada o adjunto que no cita el árbol contestan lo
	// mismo, a propósito: distinguirlos le diría a quien prueba enlaces cuáles
	// existen o existieron.
	ErrDocShareInvalid = errors.New("doc-share-invalid")
	// ErrDocShareReadOnly: el enlace es de leer y alguien intenta contestar.
	ErrDocShareReadOnly = errors.New("share-read-only")
	// ErrDocShareFull: el enlace llegó a uno de sus topes de por vida.
	ErrDocShareFull = errors.New("share-full")
)

// Los topes de por vida de un enlace, contados en la base para que valgan tras
// reiniciar y con varias réplicas (plan v2, P3 y Pedido 4). Los de por hora
// viven en el handler, en memoria.
// Variables y no constantes sólo para que las pruebas no tengan que escribir
// dos mil respuestas.
var (
	shareMaxMessages              = int64(2000)
	shareMaxResponders            = int64(100)
	shareMaxAttachments           = int64(300)
	shareMaxAttachmentBytes int64 = 1 << 30
	responderMaxMessages          = int64(400)
	// Ficheros por hora, contados en la base (vale con dos réplicas): del
	// enlace entero y de una IP en él. El limitador en memoria del handler
	// queda por delante, para el ruido.
	shareMaxFilesPerHour   = int64(160)
	shareIPMaxFilesPerHour = int64(64)
)

// ErrDocShareUploadRate: el enlace (o la IP en él) subió demasiados ficheros
// en la última hora.
var ErrDocShareUploadRate = errors.New("share-upload-rate")

// uploadIPHash: la IP de quien sube, atada al enlace: sirve para contar y no
// para saber quién es.
func uploadIPHash(shareID, ip string) string {
	if ip == "" {
		return ""
	}
	sum := sha256.Sum256([]byte("doc-share-upload|" + shareID + "|" + ip))
	return hex.EncodeToString(sum[:])
}

// DocPointEvent: lo que publica el hub cuando un hilo de una página crece.
const DocPointEvent = "doc-point:message"

// DocShareService: compartir una página con quien no tiene cuenta, y lo que
// contesta. Ver domain/doc_share.go y domain/doc_point.go.
type DocShareService struct {
	repo   *repository.DocShareRepository
	docs   *repository.DocRepository
	points *repository.DocPointRepository
	hub    *events.Hub
	inbox  Notifier
	now    func() time.Time
	// waitCap y afterCheck: como en RequestService.Wait.
	waitCap    time.Duration
	afterCheck func()
	// waitChecked: justo tras la primera mirada a la base de WaitPoints, si no
	// había nada. Es donde una prueba deja caer una respuesta para comprobar
	// que la suscripción ya estaba puesta.
	waitChecked func()
}

func NewDocShareService(repo *repository.DocShareRepository, docs *repository.DocRepository) *DocShareService {
	return &DocShareService{
		repo: repo, docs: docs, points: repo.Points(),
		now:     func() time.Time { return time.Now().UTC() },
		waitCap: 12 * time.Second,
	}
}

// WithEvents: el hub que despierta a quien espera y la campana de los avisos.
func (s *DocShareService) WithEvents(hub *events.Hub, inbox Notifier) *DocShareService {
	s.hub, s.inbox = hub, inbox
	return s
}

// ─── Lo que hace un miembro ──────────────────────────────────────────────────
// Quien llama ya comprobó que puede leer el documento.

// Create abre un enlace de leer a una página viva del documento.
func (s *DocShareService) Create(doc *domain.Doc, pageID, userID string, ttlHours int) (*domain.DocShareResponse, error) {
	return s.CreateWith(doc, pageID, userID, domain.CreateDocShareRequest{TTLHours: ttlHours})
}

func shareRequestError(reason string) error {
	return &domain.PointError{Code: "bad-share", Reason: reason}
}

// CreateWith abre un enlace con su modo, su audiencia, su lista de nombres,
// qué respuestas ve y la tarea cuyos seguidores se enteran.
func (s *DocShareService) CreateWith(doc *domain.Doc, pageID, userID string, req domain.CreateDocShareRequest) (*domain.DocShareResponse, error) {
	if !domain.ValidDocShareTTL(req.TTLHours) {
		return nil, ErrDocShareTTL
	}
	if _, err := s.docs.FindPage(doc.ID, pageID); err != nil {
		return nil, err
	}
	sh := &domain.DocShare{
		OrgID: doc.OrgID, DocID: doc.ID, PageID: pageID, CreatedBy: userID,
		ExpiresAt: s.now().Add(time.Duration(req.TTLHours) * time.Hour),
		Mode:      domain.DocShareModeRead, Sees: domain.DocShareSeesLink, Roster: []string{},
	}
	switch req.Mode {
	case "", domain.DocShareModeRead:
	case domain.DocShareModeRespond:
		sh.Mode = domain.DocShareModeRespond
	default:
		return nil, shareRequestError("a link is read or respond")
	}
	switch req.Sees {
	case "", domain.DocShareSeesLink:
	case domain.DocShareSeesPage:
		sh.Sees = domain.DocShareSeesPage
	default:
		return nil, shareRequestError("a link sees its own answers (link) or the whole page's (page)")
	}
	sh.Audience = domain.CleanName(req.Audience)
	if len([]rune(sh.Audience)) > domain.MaxShareAudience {
		return nil, shareRequestError("the audience is longer than 40 characters")
	}
	roster, err := cleanRoster(req.Roster)
	if err != nil {
		return nil, err
	}
	sh.Roster = roster
	if req.TaskID != nil && *req.TaskID != "" {
		ok, err := s.points.TaskInOrg(doc.OrgID, *req.TaskID)
		if err != nil {
			return nil, err
		}
		if !ok {
			return nil, shareRequestError("that task is not in this organization")
		}
		sh.TaskID = req.TaskID
	}
	if err := s.repo.Create(sh); err != nil {
		return nil, err
	}
	out := s.respond(*sh, domain.DocShareCounts{})
	return &out, nil
}

// cleanRoster: los mismos topes y la misma limpieza al crear un enlace que al
// cambiarle los nombres. Los repetidos se quedan en uno.
func cleanRoster(in []string) ([]string, error) {
	if len(in) > domain.MaxRosterNames {
		return nil, shareRequestError("the list of names has more than 30")
	}
	out := []string{}
	seen := map[string]bool{}
	for _, n := range in {
		n = domain.CleanName(n)
		if n == "" || len([]rune(n)) > domain.MaxRosterNameLen {
			return nil, shareRequestError("each name in the list has 1 to 60 characters")
		}
		if !seen[n] {
			seen[n] = true
			out = append(out, n)
		}
	}
	return out, nil
}

// ErrDocShareClosed: el enlace ya no abre nada (revocado o caducado) y se le
// quiere cambiar algo. 409: a un miembro sí se le dice por qué.
var ErrDocShareClosed = errors.New("share-closed")

// UpdateRoster cambia la lista de nombres de un enlace de responder sin tocar
// su token: el enlace que ya tiene el cliente sigue siendo el mismo, y lo que
// se abra después ofrece la lista nueva. Quitar un nombre no borra lo que
// contestó: sus mensajes guardan el nombre con el que se escribieron.
// Quien llama ya comprobó que puede (domain.CanEditDocShareRoster).
func (s *DocShareService) UpdateRoster(id string, names []string) (*domain.DocShareResponse, error) {
	sh, err := s.repo.FindByID(id)
	if err != nil {
		return nil, err
	}
	if !sh.Live(s.now()) {
		return nil, ErrDocShareClosed
	}
	if sh.EffectiveMode() != domain.DocShareModeRespond {
		return nil, shareRequestError("a read link has no list of names")
	}
	roster, err := cleanRoster(names)
	if err != nil {
		return nil, err
	}
	// La condición va también en la escritura: un revocar que llegue entre la
	// lectura y aquí no deja un enlace cerrado con la lista cambiada.
	changed, err := s.repo.UpdateRoster(id, roster, s.now())
	if err != nil {
		return nil, err
	}
	if !changed {
		return nil, ErrDocShareClosed
	}
	sh.Roster = roster
	counts, err := s.points.CountsForShare([]string{sh.ID})
	if err != nil {
		return nil, err
	}
	out := s.respond(*sh, counts[sh.ID])
	return &out, nil
}

// List: los enlaces vivos de una página.
func (s *DocShareService) List(doc *domain.Doc, pageID string) ([]domain.DocShareResponse, error) {
	if _, err := s.docs.FindPage(doc.ID, pageID); err != nil {
		return nil, err
	}
	rows, err := s.repo.ListLive(doc.ID, pageID, s.now())
	if err != nil {
		return nil, err
	}
	ids := make([]string, 0, len(rows))
	for _, sh := range rows {
		ids = append(ids, sh.ID)
	}
	counts, err := s.points.CountsForShare(ids)
	if err != nil {
		return nil, err
	}
	out := make([]domain.DocShareResponse, 0, len(rows))
	for _, sh := range rows {
		out = append(out, s.respond(sh, counts[sh.ID]))
	}
	return out, nil
}

// ListForOrg: los enlaces vivos de toda la organización, opcionalmente de un
// espacio. Quien llama ya comprobó que es de la organización.
func (s *DocShareService) ListForOrg(orgID, spaceID string) ([]domain.OrgDocShareResponse, error) {
	rows, err := s.repo.ListLiveForOrg(orgID, spaceID, s.now())
	if err != nil {
		return nil, err
	}
	ids := make([]string, 0, len(rows))
	for _, r := range rows {
		ids = append(ids, r.ID)
	}
	counts, err := s.points.CountsForShare(ids)
	if err != nil {
		return nil, err
	}
	out := make([]domain.OrgDocShareResponse, 0, len(rows))
	for _, r := range rows {
		out = append(out, domain.OrgDocShareResponse{
			ID: r.ID, PageID: r.PageID, PageTitle: r.PageTitle,
			DocKind: r.DocKind, OwnerID: r.OwnerID, OwnerName: r.OwnerName,
			SpaceID: r.SpaceID, SpaceName: r.SpaceName,
			ExpiresAt: r.ExpiresAt, CreatedBy: r.CreatedBy, CreatedByName: r.CreatedByName,
			Mode: r.EffectiveMode(), Audience: r.Audience, Sees: seesOf(r.DocShare),
			DocShareCounts: counts[r.ID],
			Link:           repository.SignDocShareLink(r.ID),
			Roster:         rosterOf(r.DocShare),
		})
	}
	return out, nil
}

func (s *DocShareService) Find(id string) (*domain.DocShare, error) {
	return s.repo.FindByID(id)
}

func (s *DocShareService) Revoke(id string) error {
	return s.repo.Revoke(id, s.now())
}

func seesOf(sh domain.DocShare) string {
	if sh.SeesPage() {
		return domain.DocShareSeesPage
	}
	return domain.DocShareSeesLink
}

func rosterOf(sh domain.DocShare) []string {
	if sh.Roster == nil {
		return []string{}
	}
	return sh.Roster
}

func (s *DocShareService) respond(sh domain.DocShare, counts domain.DocShareCounts) domain.DocShareResponse {
	roster := rosterOf(sh)
	return domain.DocShareResponse{
		ID: sh.ID, PageID: sh.PageID, ExpiresAt: sh.ExpiresAt,
		CreatedBy: sh.CreatedBy, CreatedByName: s.docs.AuthorName(sh.CreatedBy),
		Link: repository.SignDocShareLink(sh.ID),
		Mode: sh.EffectiveMode(), Roster: roster, Audience: sh.Audience, Sees: seesOf(sh),
		TaskID: sh.TaskID, DocShareCounts: counts,
	}
}

// ─── La puerta de quien no tiene cuenta ──────────────────────────────────────

// live: el enlace de un token, si la firma es buena y todavía abre algo.
func (s *DocShareService) live(token string) (*domain.DocShare, error) {
	id, ok := repository.VerifyDocShareLink(token)
	if !ok {
		return nil, ErrDocShareInvalid
	}
	sh, err := s.repo.FindByID(id)
	if errors.Is(err, repository.ErrDocShareNotFound) {
		return nil, ErrDocShareInvalid
	}
	if err != nil {
		return nil, err
	}
	if !sh.Live(s.now()) {
		return nil, ErrDocShareInvalid
	}
	return sh, nil
}

// responderKeyRe: la llave que elige el navegador de quien responde (32 bytes
// en base64url o en hex, con margen). Sólo viaja su hash a la base.
var responderKeyRe = regexp.MustCompile(`^[A-Za-z0-9_-]{32,128}$`)

// ResponderKeyHash: el hash de una llave válida, o "" si no hay o no vale.
func ResponderKeyHash(key string) string {
	if !responderKeyRe.MatchString(key) {
		return ""
	}
	sum := sha256.Sum256([]byte(key))
	return hex.EncodeToString(sum[:])
}

// sharedView: lo que un enlace ve ahora mismo de su árbol. Las páginas, sus
// puntos y los mensajes visibles con `seq > since`.
type sharedView struct {
	sh        *domain.DocShare
	pages     []domain.DocPage
	points    map[string][]domain.DocPagePoint
	visible   []domain.DocPointMessage // todos los visibles, para el consenso
	responder string                   // id de quien mira, si se le conoce
}

func (s *DocShareService) view(sh *domain.DocShare, keyHash string) (*sharedView, error) {
	pages, err := s.repo.SharedTree(sh.DocID, sh.PageID)
	if err != nil {
		return nil, err
	}
	if len(pages) == 0 {
		return nil, ErrDocShareInvalid
	}
	ids := make([]string, 0, len(pages))
	for _, p := range pages {
		ids = append(ids, p.ID)
	}
	pts, err := s.points.Points(ids)
	if err != nil {
		return nil, err
	}
	byPage := map[string][]domain.DocPagePoint{}
	for _, p := range pts {
		byPage[p.PageID] = append(byPage[p.PageID], p)
	}
	var filter *string
	if !sh.SeesPage() {
		filter = &sh.ID
	}
	msgs, err := s.points.Messages(sh.DocID, ids, 0, filter)
	if err != nil {
		return nil, err
	}
	v := &sharedView{sh: sh, pages: pages, points: byPage, visible: msgs}
	if keyHash != "" {
		if r, err := s.points.FindResponder(sh.ID, keyHash); err == nil && r != nil {
			v.responder = r.ID
		}
	}
	return v, nil
}

// publicPoints: los puntos de una página como los ve el enlace. Los vivos, y
// los retirados que tienen mensajes visibles. El consenso, sobre lo visible:
// un enlace que sólo ve lo suyo no deduce del recuento lo que votó el otro.
func (v *sharedView) publicPoints(pageID string) []domain.PublicPoint {
	byPoint := map[string][]domain.DocPointMessage{}
	for _, m := range v.visible {
		if m.PageID == pageID {
			byPoint[m.PointID] = append(byPoint[m.PointID], m)
		}
	}
	out := []domain.PublicPoint{}
	for _, p := range v.points[pageID] {
		msgs := byPoint[p.PointID]
		if p.RetiredAt != nil && len(msgs) == 0 {
			continue
		}
		outside := 0
		for _, m := range msgs {
			if m.Outside() {
				outside++
			}
		}
		opts := p.Options
		if opts == nil {
			opts = []string{}
		}
		out = append(out, domain.PublicPoint{
			ID: p.PointID, Kind: p.Kind, Options: opts, Text: p.Text,
			Status: domain.PointState(p.Status, outside), StatusNote: p.StatusNote, StatusAt: p.StatusAt,
			Retired: p.RetiredAt != nil, Consensus: domain.Consensus(p.Kind, msgs),
		})
	}
	return out
}

func (v *sharedView) pointHash(pageID, pointID string) (string, bool) {
	for _, p := range v.points[pageID] {
		if p.PointID == pointID {
			return p.Hash, true
		}
	}
	return "", false
}

// publicMessage: un mensaje como lo ve alguien de fuera. Ningún id de enlace,
// de quien responde ni de usuario: sólo el nombre, si es del equipo y si es suyo.
func publicMessage(m domain.DocPointMessage, responderID, currentPointHash string) domain.PublicPointMessage {
	out := domain.PublicPointMessage{
		ID: m.ID, Seq: m.Seq, PageID: m.PageID, Point: m.PointID, Kind: m.Kind,
		Name: m.NameAtTime, Team: !m.Outside(), Verified: !m.Outside(), ViaAgent: m.ViaAgent,
		Mine:    responderID != "" && m.ResponderID != nil && *m.ResponderID == responderID,
		Verdict: m.Verdict, Choice: m.Choice, AmendedText: m.AmendedText, Body: m.Body, Status: m.Status,
		Stale:     m.BaseStale || (m.Outside() && currentPointHash != "" && m.PointHash != "" && m.PointHash != currentPointHash),
		CreatedAt: m.CreatedAt,
	}
	if files := domain.PointAttachments(m, nil); len(files) > 0 {
		out.Attachments = files
		out.Attachment = &files[0]
	}
	return out
}

func deref(p *string) string {
	if p == nil {
		return ""
	}
	return *p
}

func (v *sharedView) messagesSince(since int64) ([]domain.PublicPointMessage, int64) {
	out := []domain.PublicPointMessage{}
	cursor := since
	for _, m := range v.visible {
		if m.Seq > cursor {
			cursor = m.Seq
		}
		if m.Seq <= since {
			continue
		}
		h, _ := v.pointHash(m.PageID, m.PointID)
		out = append(out, publicMessage(m, v.responder, h))
	}
	return out, cursor
}

// Public: el árbol compartido, tal y como está ahora, con lo que el enlace ve
// de las respuestas.
func (s *DocShareService) Public(token, responderKey string) (*domain.PublicSharedDoc, error) {
	sh, err := s.live(token)
	if err != nil {
		return nil, err
	}
	v, err := s.view(sh, ResponderKeyHash(responderKey))
	if err != nil {
		return nil, err
	}
	out := &domain.PublicSharedDoc{
		Title: v.pages[0].Title, ExpiresAt: sh.ExpiresAt,
		Pages: make([]domain.PublicSharedPage, 0, len(v.pages)),
		Mode:  sh.EffectiveMode(), Audience: sh.Audience,
	}
	if out.Mode == domain.DocShareModeRespond {
		out.Roster = sh.Roster
		if out.Roster == nil {
			out.Roster = []string{}
		}
	}
	for i, p := range v.pages {
		parent := p.ParentID
		if i == 0 {
			parent = nil
		}
		out.Pages = append(out.Pages, domain.PublicSharedPage{
			ID: p.ID, ParentID: parent, Title: p.Title, Body: p.Body, BodyHash: p.BodyHash,
			Points: v.publicPoints(p.ID),
		})
	}
	out.Messages, out.Cursor = v.messagesSince(0)
	return out, nil
}

// Activity: el sondeo de quien tiene la página abierta (D8). Barato: los
// mensajes nuevos por índice, los estados del registro y los hashes.
func (s *DocShareService) Activity(token, responderKey string, since int64) (*domain.PublicActivity, error) {
	sh, err := s.live(token)
	if err != nil {
		return nil, err
	}
	v, err := s.view(sh, ResponderKeyHash(responderKey))
	if err != nil {
		return nil, err
	}
	out := &domain.PublicActivity{Pages: make([]domain.PublicPageState, 0, len(v.pages))}
	for _, p := range v.pages {
		out.Pages = append(out.Pages, domain.PublicPageState{ID: p.ID, BodyHash: p.BodyHash, Points: v.publicPoints(p.ID)})
	}
	out.Messages, out.Cursor = v.messagesSince(since)
	return out, nil
}

// CanAnswer: si el enlace está vivo y deja contestar. El handler lo pregunta
// antes de leer un formulario de 30 MB: un enlace malo o de leer no hace
// gastar la subida entera.
func (s *DocShareService) CanAnswer(token string) error {
	sh, err := s.live(token)
	if err != nil {
		return err
	}
	if sh.EffectiveMode() != domain.DocShareModeRespond {
		return ErrDocShareReadOnly
	}
	return nil
}

// StoredFile: un adjunto ya subido al almacén. `Discard` lo borra; quien
// sube lo pone, y puede faltar.
type StoredFile struct {
	Path, FileName, ContentType string
	Bytes                       int64
	Discard                     func()
}

func (f *StoredFile) discard() {
	if f != nil && f.Discard != nil {
		f.Discard()
	}
}

// Uploader sube un fichero de una respuesta a `docs/<docID>/responses/`. Se
// llama **después** de validar todo y de mirar todos los topes. Dos peticiones
// a la vez pueden pasar las dos esa mirada, así que si el mensaje no se guarda
// los ficheros se borran: un fichero que no cita ningún mensaje no cuenta en
// los topes, y por la puerta pública llenaría el almacén sin tope.
type Uploader func(docID string) (*StoredFile, error)

func nonNilUploads(uploads []Uploader) []Uploader {
	out := make([]Uploader, 0, len(uploads))
	for _, u := range uploads {
		if u != nil {
			out = append(out, u)
		}
	}
	return out
}

func discardAll(files []*StoredFile) {
	for _, f := range files {
		f.discard()
	}
}

// uploadAll sube los ficheros de un mensaje, todos o ninguno: si uno falla,
// los que ya subieron se borran.
func uploadAll(docID string, uploads []Uploader) ([]*StoredFile, error) {
	stored := make([]*StoredFile, 0, len(uploads))
	for _, up := range uploads {
		f, err := up(docID)
		if err != nil {
			discardAll(stored)
			return nil, err
		}
		stored = append(stored, f)
	}
	return stored, nil
}

func messageFiles(stored []*StoredFile) []domain.DocPointMessageFile {
	out := make([]domain.DocPointMessageFile, 0, len(stored))
	for _, f := range stored {
		out = append(out, domain.DocPointMessageFile{Path: f.Path, FileName: f.FileName, ContentType: f.ContentType, Bytes: f.Bytes})
	}
	return out
}

// Respond: alguien de fuera contesta a un punto (o a la página, con `point`
// vacío). Ver domain.NormalizeAnswer para lo que admite cada tipo. `fileBytes`
// es lo que pesan todos los ficheros juntos; `uploads`, uno por fichero.
//
// El `pointHash` sale del registro, nunca del cliente. Una respuesta contra
// una versión vieja de la página se acepta si el punto está en el registro,
// vivo o retirado: se pega a su id y queda marcada (D8).
func (s *DocShareService) Respond(token, responderKey string, ans domain.PointAnswer, fileBytes int64, uploads ...Uploader) (*domain.PublicPointMessage, error) {
	uploads = nonNilUploads(uploads)
	sh, err := s.live(token)
	if err != nil {
		return nil, err
	}
	if sh.EffectiveMode() != domain.DocShareModeRespond {
		return nil, ErrDocShareReadOnly
	}
	keyHash := ResponderKeyHash(responderKey)
	if keyHash == "" {
		return nil, &domain.PointError{Code: "responder-key", Reason: "the browser did not send its key; reload the page"}
	}
	if len(uploads) > domain.MaxAnswerFiles {
		return nil, &domain.PointError{Code: "too-many-files", Reason: "an answer takes up to 8 files"}
	}
	pages, err := s.repo.SharedTree(sh.DocID, sh.PageID)
	if err != nil {
		return nil, err
	}
	var page *domain.DocPage
	for i := range pages {
		if pages[i].ID == ans.PageID {
			page = &pages[i]
		}
	}
	if page == nil {
		return nil, ErrDocShareInvalid
	}
	var pt *domain.DocPagePoint
	if ans.Point != "" {
		pt, err = s.points.Point(page.ID, ans.Point)
		if errors.Is(err, repository.ErrDocPointNotFound) {
			return nil, &domain.PointError{Code: domain.PointErrUnknown, Reason: "this page has no point " + ans.Point}
		}
		if err != nil {
			return nil, err
		}
	}
	withFile := len(uploads) > 0
	ipHash := uploadIPHash(sh.ID, ans.ClientIP)
	ans, err = domain.NormalizeAnswer(ans, pt, withFile)
	if err != nil {
		return nil, err
	}
	window := repository.UsageWindow{Since: s.now().Add(-time.Hour), IPHash: ipHash}
	fits := func(u repository.ShareUsage, mine int64, newResponder bool, files, bytes int64) error {
		switch {
		case u.Messages >= shareMaxMessages,
			newResponder && u.Responders >= shareMaxResponders,
			mine >= responderMaxMessages,
			withFile && (u.Attachments+files > shareMaxAttachments || u.AttachmentBytes+bytes > shareMaxAttachmentBytes):
			return ErrDocShareFull
		case withFile && (u.RecentFiles+files > shareMaxFilesPerHour || u.RecentFilesIP+files > shareIPMaxFilesPerHour):
			return ErrDocShareUploadRate
		}
		return nil
	}
	if withFile {
		u, mine, newResponder, err := s.points.ShareUsage(sh.ID, keyHash, window)
		if err != nil {
			return nil, err
		}
		if err := fits(u, mine, newResponder, int64(len(uploads)), fileBytes); err != nil {
			return nil, err
		}
	}
	msg := &domain.DocPointMessage{
		OrgID: sh.OrgID, DocID: sh.DocID, PageID: page.ID, PointID: ans.Point,
		ShareID: &sh.ID, Verdict: ans.Verdict, Choice: ans.Choice, AmendedText: ans.AmendedText, Body: ans.Body,
		NameAtTime: ans.Name, BaseHash: ans.BaseHash, BaseStale: ans.BaseHash != page.BodyHash,
		CreatedAt: s.now(),
	}
	if pt != nil {
		msg.PointHash = pt.Hash
	}
	stored, err := uploadAll(sh.DocID, uploads)
	if err != nil {
		return nil, err
	}
	msg.Files = messageFiles(stored)
	var total int64
	for i := range msg.Files {
		msg.Files[i].IPHash = ipHash
		total += msg.Files[i].Bytes
	}
	err = s.points.AddOutsideMessage(msg, sh.ID, keyHash, window,
		func(u repository.ShareUsage, mine int64, newResponder bool) error {
			return fits(u, mine, newResponder, int64(len(msg.Files)), total)
		})
	if err != nil {
		discardAll(stored)
		return nil, err
	}
	s.afterMessage(sh, page, msg)
	out := publicMessage(*msg, *msg.ResponderID, msg.PointHash)
	return &out, nil
}

// PublicMessageAttachment: el fichero `n` de un mensaje, sólo si ese mensaje
// es visible para el enlace (D9). Todo lo demás contesta lo mismo.
func (s *DocShareService) PublicMessageAttachment(token, messageID string, n int) (*domain.DocPointMessageFile, error) {
	sh, err := s.live(token)
	if err != nil {
		return nil, err
	}
	m, err := s.points.Message(messageID)
	if err != nil || m.DocID != sh.DocID {
		return nil, ErrDocShareInvalid
	}
	files := m.AttachedFiles()
	if n < 0 || n >= len(files) {
		return nil, ErrDocShareInvalid
	}
	if !sh.SeesPage() && m.ShareID != nil && *m.ShareID != sh.ID {
		return nil, ErrDocShareInvalid
	}
	pages, err := s.repo.SharedTree(sh.DocID, sh.PageID)
	if err != nil {
		return nil, err
	}
	for _, p := range pages {
		if p.ID == m.PageID {
			return &files[n], nil
		}
	}
	return nil, ErrDocShareInvalid
}

// PublicAttachment: un adjunto, sólo si es del documento compartido **y** lo
// cita alguna página del árbol. Un adjunto del mismo documento que sólo cita
// otra página no se abre con este enlace.
func (s *DocShareService) PublicAttachment(token, attachmentID string) (*domain.DocAttachment, error) {
	sh, err := s.live(token)
	if err != nil {
		return nil, err
	}
	att, err := s.docs.FindAttachment(attachmentID)
	if err != nil || att.DocID != sh.DocID {
		return nil, ErrDocShareInvalid
	}
	cited, err := s.repo.CitedInTree(sh.DocID, sh.PageID, att.ID)
	if err != nil {
		return nil, err
	}
	if !cited {
		return nil, ErrDocShareInvalid
	}
	return att, nil
}

// afterMessage: lo que pasa cuando un hilo crece (despertar y avisar). Ver
// doc_point_notify.go.
func (s *DocShareService) afterMessage(sh *domain.DocShare, page *domain.DocPage, m *domain.DocPointMessage) {
	s.publishPointEvent(m)
	s.notifyResponse(sh, page, m)
}

// notifyResponse: un aviso a quien abrió el enlace y a quien sigue su tarea,
// **uno por enlace y persona mientras siga el anterior sin leer**: una tarde
// de respuestas es una fila, no cuarenta. Va marcado `External`, que llega al
// diario como `external: true`: quien escucha lo lee como dato de fuera.
//
// Sólo lo causa una respuesta de fuera. Lo que escribe un miembro no avisa a
// nadie (las menciones `@usuario` ya avisan por su lado).
func (s *DocShareService) notifyResponse(sh *domain.DocShare, page *domain.DocPage, m *domain.DocPointMessage) {
	if s.inbox == nil || !m.Outside() {
		return
	}
	who := []string{sh.CreatedBy}
	if sh.TaskID != nil {
		if watchers, err := s.points.TaskWatchers(sh.OrgID, *sh.TaskID); err == nil {
			who = append(who, watchers...)
		}
	}
	link := "/tasks?page=" + page.ID
	if doc, err := s.docs.FindByID(sh.DocID); err == nil && doc != nil {
		link = "/tasks?doc=" + string(doc.OwnerKind) + ":" + doc.OwnerID + "&page=" + page.ID
	}
	group := domain.DocResponsesGroup(sh.ID)
	label := page.Title
	if sh.Audience != "" {
		label += " · " + sh.Audience
	}
	body := m.NameAtTime
	if m.PointID != "" {
		body += " · " + m.PointID
	}
	seen := map[string]bool{}
	for _, userID := range who {
		if userID == "" || seen[userID] {
			continue
		}
		seen[userID] = true
		if s.points.HasUnread(userID, group) {
			continue
		}
		s.inbox.Notify(domain.Aviso{
			UserID: userID, OrgID: sh.OrgID, Kind: domain.DocResponseKind,
			Title: page.Title, TitleKey: "notify.doc.response", TitleArgs: map[string]string{"page": page.Title},
			Body: body, Link: link, Group: group, Label: label,
			External: true,
			Extra:    map[string]any{"pageId": page.ID, "seq": m.Seq, "point": m.PointID},
		})
	}
}
