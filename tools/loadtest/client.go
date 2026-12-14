package main

import (
	"bufio"
	"bytes"
	"crypto/rand"
	"crypto/tls"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"strings"
	"time"
)

type Client struct {
	base     string
	username string
	password string
	http     *http.Client
	csrf     string
	userID   string
	cookie   string
}

type Response struct {
	Status   int
	Body     []byte
	Duration time.Duration
	Err      error
}

type Book struct {
	ID        string `json:"id"`
	ISBN      string `json:"isbn13"`
	Title     string `json:"title"`
	Available int    `json:"available_copies"`
}

func NewClient(cfg Config) (*Client, error) {
	transport := &http.Transport{
		TLSClientConfig:     &tls.Config{InsecureSkipVerify: cfg.Insecure}, //nolint:gosec
		ForceAttemptHTTP2:   true,
		MaxIdleConns:        100,
		MaxIdleConnsPerHost: 100,
		IdleConnTimeout:     90 * time.Second,
	}
	return &Client{
		base:     strings.TrimRight(cfg.BaseURL, "/"),
		username: cfg.Username,
		password: cfg.Password,
		http: &http.Client{
			Transport: transport,
			Timeout:   cfg.RequestTimeout,
		},
	}, nil
}

func (c *Client) Login() error {
	body, _ := json.Marshal(map[string]string{"username": c.username, "password": c.password})
	req, err := http.NewRequest(http.MethodPost, c.base+"/api/v1/auth/login", bytes.NewReader(body))
	if err != nil {
		return err
	}
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("Accept", "application/json")
	resp, err := c.http.Do(req)
	if err != nil {
		return err
	}
	defer resp.Body.Close()
	for _, cookie := range resp.Header.Values("Set-Cookie") {
		if pair := strings.SplitN(cookie, ";", 2)[0]; strings.HasPrefix(pair, "elib_session=") {
			c.cookie = pair
		}
	}
	raw, _ := io.ReadAll(resp.Body)
	if resp.StatusCode < 200 || resp.StatusCode >= 300 {
		return fmt.Errorf("login status %d: %s", resp.StatusCode, problemDetail(raw))
	}
	var parsed struct {
		User struct {
			ID string `json:"id"`
		} `json:"user"`
		CSRF string `json:"csrf_token"`
	}
	if err := json.Unmarshal(raw, &parsed); err != nil {
		return err
	}
	if parsed.CSRF == "" || parsed.User.ID == "" {
		return fmt.Errorf("login response missing csrf/user")
	}
	c.csrf = parsed.CSRF
	c.userID = parsed.User.ID
	return nil
}

func (c *Client) do(method, path string, body any, headers map[string]string) Response {
	started := time.Now()
	var reader io.Reader
	if body != nil {
		raw, err := json.Marshal(body)
		if err != nil {
			return Response{Duration: time.Since(started), Err: err}
		}
		reader = bytes.NewReader(raw)
	}
	req, err := http.NewRequest(method, c.base+path, reader)
	if err != nil {
		return Response{Duration: time.Since(started), Err: err}
	}
	req.Header.Set("Accept", "application/json")
	if c.cookie != "" {
		req.Header.Set("Cookie", c.cookie)
	}
	if body != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	if c.csrf != "" && method != http.MethodGet && method != http.MethodHead {
		req.Header.Set("X-CSRF-Token", c.csrf)
	}
	req.Header.Set("Origin", c.base)
	for key, value := range headers {
		req.Header.Set(key, value)
	}
	resp, err := c.http.Do(req)
	if err != nil {
		return Response{Duration: time.Since(started), Err: err}
	}
	defer resp.Body.Close()
	raw, readErr := io.ReadAll(resp.Body)
	duration := time.Since(started)
	if readErr != nil {
		return Response{Status: resp.StatusCode, Duration: duration, Err: readErr}
	}
	response := Response{Status: resp.StatusCode, Body: raw, Duration: duration}
	if resp.StatusCode < 200 || resp.StatusCode >= 300 {
		response.Err = fmt.Errorf("HTTP %d: %s", resp.StatusCode, problemDetail(raw))
	}
	return response
}

func (c *Client) ListBooks() ([]Book, error) {
	response := c.do(http.MethodGet, "/api/v1/books?limit=100", nil, nil)
	if response.Err != nil {
		return nil, response.Err
	}
	var parsed struct {
		Items []json.RawMessage `json:"items"`
	}
	if err := json.Unmarshal(response.Body, &parsed); err != nil {
		return nil, err
	}
	books := make([]Book, 0, len(parsed.Items))
	for _, raw := range parsed.Items {
		var wrapper struct {
			Book *Book `json:"book"`
		}
		if json.Unmarshal(raw, &wrapper) == nil && wrapper.Book != nil && wrapper.Book.ID != "" {
			books = append(books, *wrapper.Book)
			continue
		}
		var book Book
		if json.Unmarshal(raw, &book) == nil {
			books = append(books, book)
		}
	}
	return books, nil
}

func (c *Client) SeedBooks(count, copies int) error {
	books, err := c.ListBooks()
	if err != nil {
		return err
	}
	if len(books) >= count {
		fmt.Printf("seed: already have %d books\n", len(books))
		return nil
	}
	isbns := []string{
		"9787115596024", "9780306406157", "9780131103627", "9780132350884",
		"9780201633610", "9780321334614", "9780134494166", "9780135957059",
		"9781491950357", "9780134685991", "9780262033848", "9780133594140",
	}
	for index, isbn := range isbns {
		if len(books) >= count {
			break
		}
		if hasISBN(books, isbn) {
			continue
		}
		response := c.do(http.MethodPost, "/api/v1/books/from-isbn",
			map[string]any{"isbn": isbn, "add_copy": false}, nil)
		if response.Err != nil {
			fmt.Printf("seed: %s failed: %v\n", isbn, response.Err)
			continue
		}
		var parsed struct {
			Book Book `json:"book"`
		}
		if err := json.Unmarshal(response.Body, &parsed); err != nil || parsed.Book.ID == "" {
			fmt.Printf("seed: %s invalid response\n", isbn)
			continue
		}
		var lastErr error
		for i := 1; i < copies; i++ {
			add := c.do(http.MethodPost, "/api/v1/books/"+parsed.Book.ID+"/copies", map[string]any{}, nil)
			if add.Err != nil {
				lastErr = add.Err
				break
			}
		}
		if lastErr != nil {
			fmt.Printf("seed: %s copies partial: %v\n", isbn, lastErr)
		} else {
			fmt.Printf("seed: %d/%d %s (%s)\n", len(books)+index+1, count, isbn, parsed.Book.ID)
		}
		books, _ = c.ListBooks()
	}
	return nil
}

func hasISBN(books []Book, isbn string) bool {
	for _, book := range books {
		if book.ISBN == isbn {
			return true
		}
	}
	return false
}

func (c *Client) SSEWait(eventsURL string) (time.Duration, error) {
	started := time.Now()
	if strings.HasPrefix(eventsURL, "/") {
		eventsURL = c.base + eventsURL
	}
	req, err := http.NewRequest(http.MethodGet, eventsURL, nil)
	if err != nil {
		return 0, err
	}
	req.Header.Set("Accept", "text/event-stream")
	req.Header.Set("Origin", c.base)
	if c.cookie != "" {
		req.Header.Set("Cookie", c.cookie)
	}
	resp, err := c.http.Do(req)
	if err != nil {
		return 0, err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		raw, _ := io.ReadAll(resp.Body)
		return 0, fmt.Errorf("SSE HTTP %d: %s", resp.StatusCode, problemDetail(raw))
	}
	scanner := bufio.NewScanner(resp.Body)
	scanner.Buffer(make([]byte, 0, 64*1024), 1024*1024)
	for scanner.Scan() {
		line := strings.TrimSpace(scanner.Text())
		if !strings.HasPrefix(line, "data:") {
			continue
		}
		raw := strings.TrimSpace(strings.TrimPrefix(line, "data:"))
		var event struct {
			State string `json:"state"`
		}
		if json.Unmarshal([]byte(raw), &event) != nil {
			continue
		}
		switch event.State {
		case "succeeded":
			return time.Since(started), nil
		case "failed":
			return time.Since(started), fmt.Errorf("job failed")
		case "cancelled":
			return time.Since(started), fmt.Errorf("job cancelled")
		}
	}
	if err := scanner.Err(); err != nil {
		return time.Since(started), err
	}
	return time.Since(started), fmt.Errorf("SSE ended before terminal state")
}

func newID() string {
	var raw [16]byte
	_, _ = rand.Read(raw[:])
	return hex.EncodeToString(raw[:])
}

func parseJobPaths(raw []byte) (string, string, error) {
	var parsed struct {
		JobID       string `json:"job_id"`
		EventsURL   string `json:"events_url"`
		DownloadURL string `json:"download_url"`
	}
	if err := json.Unmarshal(raw, &parsed); err != nil {
		return "", "", err
	}
	if parsed.JobID == "" || parsed.EventsURL == "" {
		return "", "", fmt.Errorf("missing job id/events_url")
	}
	return parsed.JobID, parsed.DownloadURL, nil
}

func problemDetail(raw []byte) string {
	var parsed struct {
		Detail string `json:"detail"`
		Title  string `json:"title"`
	}
	if json.Unmarshal(raw, &parsed) == nil {
		if parsed.Detail != "" {
			return parsed.Detail
		}
		if parsed.Title != "" {
			return parsed.Title
		}
	}
	return strings.TrimSpace(string(raw))
}
