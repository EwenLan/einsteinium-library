package main

import (
	"fmt"
	"sort"
	"strings"
	"sync"
	"time"
)

type sample struct {
	duration time.Duration
	success  bool
	status   int
	err      string
}

type Summary struct {
	Count      int            `json:"count"`
	Success    int            `json:"success"`
	Errors     int            `json:"errors"`
	RPS        float64        `json:"rps"`
	P50Ms      float64        `json:"p50_ms"`
	P95Ms      float64        `json:"p95_ms"`
	P99Ms      float64        `json:"p99_ms"`
	MaxMs      float64        `json:"max_ms"`
	ErrorTypes map[string]int `json:"error_types,omitempty"`
}

type Report struct {
	Mode        string             `json:"mode"`
	Concurrency int                `json:"concurrency"`
	DurationSec float64            `json:"duration_sec"`
	Books       int                `json:"books"`
	Totals      Summary            `json:"totals"`
	Endpoints   map[string]Summary `json:"endpoints"`
}

type Metrics struct {
	mu      sync.Mutex
	samples map[string][]sample
	start   time.Time
}

func NewMetrics(concurrency int) *Metrics {
	_ = concurrency
	return &Metrics{samples: map[string][]sample{}, start: time.Now()}
}

func (m *Metrics) Reset() {
	m.mu.Lock()
	defer m.mu.Unlock()
	m.samples = map[string][]sample{}
	m.start = time.Now()
}

func (m *Metrics) Record(endpoint string, duration time.Duration, status int, err error) {
	entry := sample{duration: duration, success: err == nil && status >= 200 && status < 300, status: status}
	if err != nil {
		entry.err = err.Error()
	} else if status < 200 || status >= 300 {
		entry.err = fmt.Sprintf("HTTP %d", status)
	}
	m.mu.Lock()
	m.samples[endpoint] = append(m.samples[endpoint], entry)
	m.mu.Unlock()
}

func (m *Metrics) Total() int64 {
	m.mu.Lock()
	defer m.mu.Unlock()
	var total int64
	for _, entries := range m.samples {
		total += int64(len(entries))
	}
	return total
}

func (m *Metrics) Snapshot(cfg Config, books []Book, elapsed time.Duration) *Report {
	m.mu.Lock()
	defer m.mu.Unlock()
	report := &Report{
		Mode:        cfg.Mode,
		Concurrency: cfg.Concurrency,
		DurationSec: elapsed.Seconds(),
		Books:       len(books),
		Endpoints:   map[string]Summary{},
	}
	var all []sample
	for endpoint, entries := range m.samples {
		summary := summarize(entries, elapsed)
		report.Endpoints[endpoint] = summary
		all = append(all, entries...)
	}
	report.Totals = summarize(all, elapsed)
	return report
}

func summarize(entries []sample, elapsed time.Duration) Summary {
	summary := Summary{Count: len(entries)}
	if len(entries) == 0 {
		return summary
	}
	latencies := make([]time.Duration, 0, len(entries))
	errors := map[string]int{}
	for _, entry := range entries {
		latencies = append(latencies, entry.duration)
		if entry.success {
			summary.Success++
		} else {
			summary.Errors++
			key := entry.err
			if key == "" {
				key = "unknown"
			}
			errors[key]++
		}
	}
	sort.Slice(latencies, func(i, j int) bool { return latencies[i] < latencies[j] })
	summary.RPS = float64(len(entries)) / elapsed.Seconds()
	summary.P50Ms = percentile(latencies, 0.50)
	summary.P95Ms = percentile(latencies, 0.95)
	summary.P99Ms = percentile(latencies, 0.99)
	summary.MaxMs = float64(latencies[len(latencies)-1].Microseconds()) / 1000
	if len(errors) > 0 {
		summary.ErrorTypes = errors
	}
	return summary
}

func percentile(sorted []time.Duration, fraction float64) float64 {
	if len(sorted) == 0 {
		return 0
	}
	index := int(float64(len(sorted)-1) * fraction)
	return float64(sorted[index].Microseconds()) / 1000
}

func (r *Report) Text() string {
	var builder strings.Builder
	fmt.Fprintf(&builder, "mode=%s concurrency=%d duration=%.2fs books=%d\n",
		r.Mode, r.Concurrency, r.DurationSec, r.Books)
	fmt.Fprintf(&builder,
		"total: count=%d success=%d errors=%d rps=%.2f p50=%.2fms p95=%.2fms p99=%.2fms max=%.2fms\n",
		r.Totals.Count, r.Totals.Success, r.Totals.Errors, r.Totals.RPS,
		r.Totals.P50Ms, r.Totals.P95Ms, r.Totals.P99Ms, r.Totals.MaxMs)
	endpoints := make([]string, 0, len(r.Endpoints))
	for endpoint := range r.Endpoints {
		endpoints = append(endpoints, endpoint)
	}
	sort.Strings(endpoints)
	for _, endpoint := range endpoints {
		summary := r.Endpoints[endpoint]
		fmt.Fprintf(&builder, "%-32s count=%-6d ok=%-6d err=%-5d rps=%-7.2f p50=%-7.2f p95=%-7.2f p99=%-7.2f max=%-7.2fms\n",
			endpoint, summary.Count, summary.Success, summary.Errors, summary.RPS,
			summary.P50Ms, summary.P95Ms, summary.P99Ms, summary.MaxMs)
		if len(summary.ErrorTypes) > 0 {
			for err, count := range summary.ErrorTypes {
				fmt.Fprintf(&builder, "  error %d: %s\n", count, err)
			}
		}
	}
	return builder.String()
}
