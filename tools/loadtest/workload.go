package main

import (
	"encoding/json"
	"fmt"
	"net/http"
	"time"
)

func (c *Client) ReadCycle(metrics *Metrics) {
	endpoints := []string{
		"/api/v1/health",
		"/api/v1/ready",
		"/api/v1/books?limit=20",
		"/api/v1/tags",
		"/api/v1/metrics",
	}
	for _, endpoint := range endpoints {
		response := c.do(http.MethodGet, endpoint, nil, nil)
		metrics.Record(endpoint, response.Duration, response.Status, response.Err)
	}
}

func (c *Client) WriteCycle(worker int, book Book, metrics *Metrics) {
	if book.ID == "" {
		metrics.Record("borrow", 0, 0, fmt.Errorf("no available test book"))
		time.Sleep(50 * time.Millisecond)
		return
	}
	borrowKey := fmt.Sprintf("load-borrow-%d-%s", worker, newID())
	borrow := c.do(http.MethodPost, "/api/v1/loans", map[string]any{
		"book_id":       book.ID,
		"borrower_name": fmt.Sprintf("LoadTest-%d", worker),
	}, map[string]string{"Idempotency-Key": borrowKey})
	metrics.Record("borrow", borrow.Duration, borrow.Status, borrow.Err)
	if borrow.Err != nil {
		return
	}
	var parsed struct {
		ID string `json:"id"`
	}
	if err := json.Unmarshal(borrow.Body, &parsed); err != nil || parsed.ID == "" {
		metrics.Record("return", 0, 0, fmt.Errorf("borrow response missing id"))
		return
	}
	returnKey := fmt.Sprintf("load-return-%d-%s", worker, newID())
	returned := c.do(http.MethodPost, "/api/v1/loans/"+parsed.ID+"/return", map[string]any{},
		map[string]string{"Idempotency-Key": returnKey})
	metrics.Record("return", returned.Duration, returned.Status, returned.Err)
}

func (c *Client) ExportCycle(metrics *Metrics) {
	submit := c.do(http.MethodPost, "/api/v1/jobs/export", map[string]any{}, nil)
	metrics.Record("export_submit", submit.Duration, submit.Status, submit.Err)
	if submit.Err != nil {
		return
	}
	jobID, downloadURL, err := parseJobPaths(submit.Body)
	if err != nil {
		metrics.Record("export_e2e", submit.Duration, submit.Status, err)
		return
	}
	eventsURL := c.base + "/api/v1/jobs/" + jobID + "/events"
	sseDuration, err := c.SSEWait(eventsURL)
	metrics.Record("export_sse", sseDuration, 200, err)
	if err != nil {
		metrics.Record("export_e2e", submit.Duration+sseDuration, 500, err)
		return
	}
	if downloadURL == "" {
		downloadURL = "/api/v1/jobs/" + jobID + "/download"
	}
	download := c.do(http.MethodGet, downloadURL, nil, nil)
	metrics.Record("export_download", download.Duration, download.Status, download.Err)
	total := submit.Duration + sseDuration + download.Duration
	var finalErr error
	if download.Err != nil {
		finalErr = fmt.Errorf("job %s: %w", jobID, download.Err)
	}
	metrics.Record("export_e2e", total, 200, finalErr)
}
