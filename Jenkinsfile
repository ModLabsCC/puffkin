// Temporary: compares Vanilla with the newest Puffkin every night. benchmarks/servers.md says how.
// Delete this branch and Jenkins removes the job.
pipeline {
    agent { label 'hetzner-node-2' }

    parameters {
        // The first one is what runs every night.
        choice(name: 'TESTS', choices: [
            'basic', 'all',
            'startup', 'empty', 'players', 'chunks', 'tnt',
            'animals', 'far_animals', 'monsters', 'villagers', 'redstone', 'items',
        ], description: 'basic: startup, empty, players, chunks and tnt, about 13 minutes. all: every test, about half an hour. Or only one of them.')
    }

    options {
        timestamps()
        disableConcurrentBuilds()
        buildDiscarder(logRotator(numToKeepStr: '60'))
    }

    triggers {
        cron('TZ=Europe/Berlin\nH 4 * * *')
    }

    stages {
        stage('Compare servers') {
            // A push only updates the form above.
            when {
                not {
                    anyOf {
                        triggeredBy 'BranchEventCause'
                        triggeredBy 'BranchIndexingCause'
                    }
                }
            }
            steps {
                sh 'rm -rf target/testbench'
                // Not in the options, because there the time in the queue counts as well.
                timeout(time: params.TESTS == 'all' ? 60 : 30, unit: 'MINUTES') {
                    sh './ci/testbench.sh'
                }
            }
            post {
                always {
                    archiveArtifacts artifacts: 'target/testbench/servers.json', allowEmptyArchive: true
                }
            }
        }
    }
}
