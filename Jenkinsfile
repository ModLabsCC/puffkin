pipeline {
    agent { label 'hetzner-node-2' }

    options {
        timestamps()
        skipDefaultCheckout(true)
        disableConcurrentBuilds()
        buildDiscarder(logRotator(numToKeepStr: '15', artifactNumToKeepStr: '5'))
        timeout(time: 60, unit: 'MINUTES')
    }

    triggers {
        pollSCM('H/5 * * * *')
    }

    stages {
        stage('Build and test') {
            when {
                expression {
                    if (env.CHANGE_ID) {
                        // Only pull requests from this repository may run on this build node.
                        return !env.CHANGE_FORK && env.CHANGE_TARGET == 'main'
                    }
                    return !env.BRANCH_NAME || env.BRANCH_NAME == 'main'
                }
            }
            steps {
                deleteDir()
                checkout scm
                sh './ci/jenkins-build.sh'
            }
            post {
                always {
                    junit testResults: 'target/jenkins/junit.xml', allowEmptyResults: false
                }
                success {
                    archiveArtifacts artifacts: 'target/jenkins/blazekin-X64-Linux,target/jenkins/blazekin-X64-Linux.sha256', fingerprint: true
                }
            }
        }
        stage('Update test server') {
            when {
                expression { env.BRANCH_NAME == 'main' }
            }
            steps {
                // Only queues the build. The updater on this node installs it and undoes a failed start.
                sh '/srv/blazekin-parity/update/deliver "$(git rev-parse HEAD)" target/jenkins/blazekin-X64-Linux'
            }
        }
    }
}
