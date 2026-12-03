<?php
/**
 * ALR V6 Laravel & PHP Integration Service (/v1/systemone + /api/v1/learning-lab).
 *
 * Drop into `app/Services/AlrDecisionService.php` in any Laravel 10/11/12 app
 * and register `ALR_BASE_URL` / `ALR_API_KEY` in `config/services.php`.
 * Runs standalone via `php examples/integrations/php/AlrDecisionService.php --live`.
 */

declare(strict_types=1);

namespace App\Services;

use RuntimeException;

final class AlrDecisionService
{
    public function __construct(
        private readonly string $baseUrl = 'http://127.0.0.1:3000',
        private readonly string $apiKey = '',
        private readonly int $timeoutSeconds = 10,
    ) {
    }

    public static function fromEnv(): self
    {
        return new self(
            getenv('ALR_BASE_URL') ?: 'http://127.0.0.1:3000',
            getenv('ALR_API_KEY') ?: '',
            (int) (getenv('ALR_TIMEOUT_SECONDS') ?: 10),
        );
    }

    /**
     * Classify a support ticket, transaction, or compliance state via local ALR /v1/systemone.
     *
     * Note: Confidence (`calibrated_probability`) never authorizes a financial/irreversible action;
     * callers must enforce `status` and deterministic policy before committing writes.
     */
    public function decide(string $state, array $questions): array
    {
        return $this->requestJson('POST', '/v1/systemone', [
            'state' => $state,
            'questions' => $questions,
        ]);
    }

    /**
     * Evaluate multi-question evidence-grounded ALR Decisions (`POST /v1/decisions`).
     */
    public function decisions(array $evidence, array $questions, string $prompt = '', string $compatibility = 'exa_decisions'): array
    {
        $payload = [
            'evidence' => $evidence,
            'questions' => $questions,
            'compatibility' => $compatibility,
            'profile' => 'balanced',
        ];
        if ($prompt !== '') {
            $payload['decisionPrompt'] = $prompt;
        }
        return $this->requestJson('POST', '/v1/decisions', $payload);
    }

    public function learningLabStatus(): array
    {
        return $this->requestJson('GET', '/api/v1/learning-lab/status');
    }

    private function requestJson(string $method, string $path, ?array $payload = null): array
    {
        $url = rtrim($this->baseUrl, '/') . $path;
        $headers = ['Content-Type: application/json', 'Accept: application/json'];
        if ($this->apiKey !== '') {
            $headers[] = 'Authorization: Bearer ' . $this->apiKey;
        }
        $opts = [
            'http' => [
                'method' => $method,
                'header' => implode("\r\n", $headers),
                'timeout' => $this->timeoutSeconds,
                'ignore_errors' => true,
            ],
        ];
        if ($payload !== null) {
            $opts['http']['content'] = json_encode($payload, JSON_THROW_ON_ERROR);
        }
        $context = stream_context_create($opts);
        $raw = @file_get_contents($url, false, $context);
        if ($raw === false) {
            throw new RuntimeException("ALR HTTP request failed for {$method} {$url}");
        }
        return json_decode($raw, true, 512, JSON_THROW_ON_ERROR);
    }
}

if (PHP_SAPI === 'cli' && realpath($_SERVER['SCRIPT_FILENAME'] ?? '') === __FILE__) {
    $svc = AlrDecisionService::fromEnv();
    $sampleQuestions = [
        'intent' => [
            'type' => 'choice',
            'instructions' => 'Classify customer support request',
            'criteria' => [
                'cancel_transfer' => 'cancel pending wire or bank transfer',
                'Refund_not_showing_up' => 'missing refund after return',
                'declined_card_payment' => 'card payment refused at terminal',
            ],
        ],
    ];
    if (in_array('--dry-run', $argv ?? [], true)) {
        echo json_encode([
            'laravel_service' => AlrDecisionService::class,
            'endpoint' => '/v1/systemone',
            'questions' => $sampleQuestions,
        ], JSON_PRETTY_PRINT) . PHP_EOL;
    } else {
        $resp = $svc->decide('Please cancel my pending wire transfer right now.', $sampleQuestions);
        $status = $svc->learningLabStatus();
        echo json_encode([
            'decide_response_answers' => $resp['answers'] ?? null,
            'learning_lab_version' => $status['lab_version'] ?? null,
        ], JSON_THROW_ON_ERROR) . PHP_EOL;
    }
}
